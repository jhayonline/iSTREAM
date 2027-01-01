use istream_server::app::App;
use loco_rs::testing::prelude::*;
use serde_json::{json, Value};
use serial_test::serial;

#[tokio::test]
#[serial]
async fn reports_health_and_providers() {
    request::<App, _, _>(|request, _ctx| async move {
        let health: Value = request.get("/api/health").await.json();
        assert_eq!(health["status"], "OK");

        let status: Value = request.get("/api/status").await.json();
        assert_eq!(status["success"], true);
        assert!(status["providers"]
            .as_array()
            .is_some_and(|list| !list.is_empty()));

        let unknown = request.get("/api/no-such-route").await;
        assert_eq!(unknown.status_code(), 404);
        assert_eq!(unknown.json::<Value>()["success"], false);
    })
    .await;
}

#[tokio::test]
#[serial]
async fn overrides_are_applied_and_removed() {
    request::<App, _, _>(|request, _ctx| async move {
        let before: Value = request.get("/api/config").await.json();
        assert_eq!(before["merged"]["movieboxHost"], "moviebox.ph");
        assert_eq!(before["merged"]["enableVixsrcProvider"], true);

        let patch = json!({
            "movieboxHost": "example.test",
            "enableVixsrcProvider": "false",
            "tmdbApiKeys": "one, two;one",
        });
        assert_eq!(
            request.post("/api/config").json(&patch).await.status_code(),
            200
        );

        let after: Value = request.get("/api/config").await.json();
        assert_eq!(after["override"]["movieboxHost"], "example.test");
        assert_eq!(after["merged"]["movieboxHost"], "example.test");
        assert_eq!(after["merged"]["enableVixsrcProvider"], false);
        assert_eq!(after["merged"]["tmdbApiKeys"], json!(["one", "two"]));

        let providers: Value = request.get("/api/providers").await.json();
        let vixsrc = providers["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == "vixsrc");
        assert_eq!(vixsrc.unwrap()["enabled"], false);

        let reset =
            json!({ "movieboxHost": null, "enableVixsrcProvider": null, "tmdbApiKeys": null });
        assert_eq!(
            request.post("/api/config").json(&reset).await.status_code(),
            200
        );
        let restored: Value = request.get("/api/config").await.json();
        assert_eq!(restored["override"], json!({}));
        assert_eq!(restored["merged"]["movieboxHost"], "moviebox.ph");
    })
    .await;
}

#[tokio::test]
#[serial]
async fn counts_the_requests_it_answers() {
    request::<App, _, _>(|request, _ctx| async move {
        request.get("/api/health").await;
        request.get("/api/streams/anime/x").await;
        let body = request
            .get("/api/metrics")
            .await
            .json::<serde_json::Value>();
        assert_eq!(body["success"], true);
        assert!(body["requestsTotal"].as_u64().unwrap() >= 2);
        assert!(body["lastRequestAt"].as_u64().unwrap() > 0);
        assert_eq!(body["serverErrors"], 0);
    })
    .await;
}
