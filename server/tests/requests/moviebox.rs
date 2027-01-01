use istream_server::app::App;
use loco_rs::testing::prelude::*;
use serde_json::Value;
use serial_test::serial;

// Only the checks that answer without calling MovieBox itself.
#[tokio::test]
#[serial]
async fn rejects_requests_missing_their_query() {
    request::<App, _, _>(|request, _ctx| async move {
        for (path, error) in [
            ("/api/moviebox/section", "title query required"),
            ("/api/moviebox/search", "keyword query required"),
            ("/api/moviebox/info", "path query required"),
        ] {
            let res = request.get(path).await;
            assert_eq!(res.status_code(), 400, "{path}");
            assert_eq!(res.json::<Value>()["error"], error, "{path}");
        }
    })
    .await;
}
