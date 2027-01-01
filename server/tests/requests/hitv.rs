use istream_server::app::App;
use loco_rs::testing::prelude::*;
use serde_json::Value;
use serial_test::serial;

// Only the checks that answer without calling the upstream API.
#[tokio::test]
#[serial]
async fn lists_the_filter_choices() {
    request::<App, _, _>(|request, _ctx| async move {
        for (path, first, count) in [
            ("/api/hitv/genres", "All", 30),
            ("/api/hitv/countries", "All", 32),
            ("/api/hitv/categories", "Drama", 4),
            ("/api/hitv/sorts", "ForYou", 6),
            ("/api/sflix/genres", "All", 30),
        ] {
            let res = request.get(path).await;
            assert_eq!(res.status_code(), 200, "{path}");
            let names = res.json::<Vec<String>>();
            assert_eq!(names.len(), count, "{path}");
            assert_eq!(names[0], first, "{path}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn search_needs_a_query() {
    request::<App, _, _>(|request, _ctx| async move {
        let res = request.get("/api/hitv/search").await;
        assert_eq!(res.status_code(), 400);
        assert_eq!(res.json::<Value>()["error"], "Query required");
    })
    .await;
}
