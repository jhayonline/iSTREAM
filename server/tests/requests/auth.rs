use istream_server::{app::App, models::users};
use loco_rs::testing::prelude::*;
use serde_json::{json, Value};
use serial_test::serial;

#[tokio::test]
#[serial]
async fn signs_in_with_the_session_cookie() {
    request::<App, _, _>(|request, ctx| async move {
        let admin = users::RegisterParams {
            email: "admin@example.com".to_string(),
            password: "a-long-password".to_string(),
            name: "tester".to_string(),
        };
        users::Model::create_with_password(&ctx.db, &admin)
            .await
            .unwrap();

        let anonymous: Value = request.get("/auth/session").await.json();
        assert_eq!(anonymous["authenticated"], false);

        let rejected = request
            .post("/auth/login")
            .json(&json!({ "username": "tester", "password": "wrong" }))
            .await;
        assert_eq!(rejected.status_code(), 401);
        assert_eq!(rejected.json::<Value>()["error"], "INVALID_CREDENTIALS");

        let accepted = request
            .post("/auth/login")
            .json(&json!({ "username": "tester", "password": "a-long-password" }))
            .await;
        assert_eq!(accepted.status_code(), 200);
        let cookie = accepted.header("set-cookie").to_str().unwrap().to_string();
        assert!(cookie.starts_with("session=") && cookie.contains("HttpOnly"));
        let cookie = cookie.split(';').next().unwrap().to_string();

        let session: Value = request
            .get("/auth/session")
            .add_header("cookie", &cookie)
            .await
            .json();
        assert_eq!(session["authenticated"], true);
        assert_eq!(session["username"], "tester");

        let too_short = request
            .post("/auth/change-password")
            .add_header("cookie", &cookie)
            .json(&json!({ "oldPassword": "a-long-password", "newPassword": "short" }))
            .await;
        assert_eq!(too_short.status_code(), 400);

        let changed = request
            .post("/auth/change-password")
            .add_header("cookie", &cookie)
            .json(&json!({ "oldPassword": "a-long-password", "newPassword": "another-password" }))
            .await;
        assert_eq!(changed.status_code(), 200);
        let user = users::Model::find_by_login(&ctx.db, "tester")
            .await
            .unwrap();
        assert!(user.verify_password("another-password"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn changing_a_password_needs_a_session() {
    request::<App, _, _>(|request, _ctx| async move {
        let res = request
            .post("/auth/change-password")
            .json(&json!({ "oldPassword": "a", "newPassword": "another-password" }))
            .await;
        assert_eq!(res.status_code(), 401);
    })
    .await;
}
