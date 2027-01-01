use istream_server::app::App;
use loco_rs::testing::prelude::*;
use serde_json::Value;
use serial_test::serial;

// The test settings carry no TMDB key, so nothing here leaves the machine.
#[tokio::test]
#[serial]
async fn says_when_the_key_is_missing() {
    request::<App, _, _>(|request, _ctx| async move {
        for path in [
            "/api/tmdb/search?q=dune",
            "/api/tmdb/trending",
            "/api/tmdb/popular?type=tv",
            "/api/tmdb/movie/now-playing",
            "/api/tmdb/movie/popular",
            "/api/tmdb/tv/popular",
        ] {
            let res = request.get(path).await;
            assert_eq!(res.status_code(), 503, "{path}");
            assert_eq!(
                res.json::<Value>()["error"],
                "TMDB key is not configured",
                "{path}"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn search_needs_a_query() {
    request::<App, _, _>(|request, _ctx| async move {
        let res = request.get("/api/tmdb/search").await;
        assert_eq!(res.status_code(), 400);
    })
    .await;
}
