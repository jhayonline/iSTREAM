use istream_server::app::App;
use loco_rs::testing::prelude::*;
use serde_json::Value;
use serial_test::serial;

#[tokio::test]
#[serial]
async fn rejects_unknown_kinds() {
    request::<App, _, _>(|request, _ctx| async move {
        let res = request.get("/api/play/podcast/1").await;
        assert_eq!(res.status_code(), 400);
        assert_eq!(res.json::<Value>()["error"], "INVALID_TYPE");
    })
    .await;
}

// Without a TMDB key there is no title to look up, so nothing goes upstream.
#[tokio::test]
#[serial]
async fn says_when_nothing_was_found() {
    request::<App, _, _>(|request, _ctx| async move {
        let res = request.get("/api/play/movie/27205?redirect=1").await;
        assert_eq!(res.status_code(), 404);
        assert_eq!(res.json::<Value>()["error"], "No streams found");
    })
    .await;
}
