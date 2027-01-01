use istream_server::app::App;
use loco_rs::testing::prelude::*;
use serde_json::Value;
use serial_test::serial;

// Only the checks that answer without calling the LiveTV site.
#[tokio::test]
#[serial]
async fn only_fetches_fixture_pages_of_the_site() {
    request::<App, _, _>(|request, _ctx| async move {
        let res = request.get("/api/livetv/match").await;
        assert_eq!(res.status_code(), 400);
        assert_eq!(res.json::<Value>()["error"], "Missing url parameter");

        for url in [
            "http://127.0.0.1:5432/",
            "https://example.com/enx/eventinfo/1/",
            "file:///etc/passwd",
        ] {
            let res = request
                .get("/api/livetv/match")
                .add_query_param("url", url)
                .await;
            assert_eq!(res.status_code(), 400, "{url}");
            assert_eq!(
                res.json::<Value>()["error"],
                "url must be a LiveTV fixture address",
                "{url}"
            );
        }
    })
    .await;
}
