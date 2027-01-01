use istream_server::app::App;
use loco_rs::testing::prelude::*;
use serde_json::Value;
use serial_test::serial;

#[tokio::test]
#[serial]
async fn rejects_unknown_kinds() {
    request::<App, _, _>(|request, _ctx| async move {
        for path in ["/api/streams/podcast/1", "/api/streams/podcast/1/live"] {
            let res = request.get(path).await;
            assert_eq!(res.status_code(), 400, "{path}");
            assert_eq!(res.json::<Value>()["error"], "INVALID_TYPE", "{path}");
        }
    })
    .await;
}

// Without a TMDB key there is no title to look up, so nothing goes upstream.
#[tokio::test]
#[serial]
async fn finds_nothing_without_a_tmdb_key() {
    request::<App, _, _>(|request, _ctx| async move {
        let body = request
            .get("/api/streams/movie/27205")
            .await
            .json::<Value>();
        assert_eq!(body["success"], true);
        assert_eq!(body["count"], 0);

        let events = request.get("/api/streams/movie/27205/live").await;
        assert_eq!(events.header("content-type"), "text/event-stream");
        assert_eq!(events.headers().get_all("content-type").iter().count(), 1);
        assert!(events.text().starts_with("event: done\ndata: {"));
    })
    .await;
}

#[tokio::test]
#[serial]
async fn drama_and_anime_answer_empty() {
    request::<App, _, _>(|request, _ctx| async move {
        for path in [
            "/api/streams/drama/tv/1",
            "/api/streams/anime/anything/at/all",
        ] {
            let body = request.get(path).await.json::<Value>();
            assert_eq!(body["success"], true, "{path}");
            assert_eq!(body["streams"], serde_json::json!([]), "{path}");
        }
    })
    .await;
}
