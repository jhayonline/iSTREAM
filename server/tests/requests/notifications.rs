use istream_server::{app::App, models::device_tokens};
use loco_rs::testing::prelude::*;
use serde_json::{json, Value};
use serial_test::serial;

#[tokio::test]
#[serial]
async fn remembers_each_device_once() {
    request::<App, _, _>(|request, ctx| async move {
        let res = request
            .post("/api/notifications/register")
            .json(&json!({}))
            .await;
        assert_eq!(res.status_code(), 400);
        assert_eq!(res.json::<Value>()["error"], "fcm_token required");

        for token in ["device-a", "device-a", "device-b"] {
            let res = request
                .post("/api/notifications/register")
                .json(&json!({ "fcm_token": token }))
                .await;
            assert_eq!(res.status_code(), 200, "{token}");
        }
        assert_eq!(device_tokens::Model::count(&ctx.db).await.unwrap(), 2);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn the_digest_needs_the_secret() {
    request::<App, _, _>(|request, _ctx| async move {
        for path in [
            "/api/notifications/cron",
            "/api/notifications/test",
            "/api/notifications/cron?secret=wrong",
        ] {
            let res = request.get(path).await;
            assert_eq!(res.status_code(), 403, "{path}");
            assert_eq!(res.json::<Value>()["error"], "invalid secret", "{path}");
        }
        // The test settings carry no TMDB key, so the digest is empty and offline.
        let body = request
            .get("/api/notifications/cron?secret=test-secret")
            .await
            .json::<Value>();
        assert_eq!(body["success"], true);
        assert_eq!(body["sent"], 0);
        assert_eq!(body["items"], json!([]));
    })
    .await;
}
