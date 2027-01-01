use istream_server::app::App;
use loco_rs::testing::prelude::*;
use serde_json::Value;
use serial_test::serial;

#[tokio::test]
#[serial]
async fn search_needs_a_query() {
    request::<App, _, _>(|request, _ctx| async move {
        let res = request.get("/api/kdrama/search").await;
        assert_eq!(res.status_code(), 400);
        assert_eq!(res.json::<Value>()["error"], "Query required");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn streams_are_an_honest_empty_list() {
    request::<App, _, _>(|request, _ctx| async move {
        for (path, episode) in [
            ("/api/kdrama/streams/42", "1"),
            ("/api/kdrama/streams/42/7", "7"),
        ] {
            let body = request.get(path).await.json::<Value>();
            assert_eq!(body["success"], true, "{path}");
            assert_eq!(body["showId"], "42", "{path}");
            assert_eq!(body["episode"], episode, "{path}");
            assert_eq!(body["count"], 0, "{path}");
            assert!(body["message"].is_string(), "{path}");
        }
    })
    .await;
}
