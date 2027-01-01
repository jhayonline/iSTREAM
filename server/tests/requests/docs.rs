use istream_server::app::App;
use loco_rs::testing::prelude::*;
use serde_json::Value;
use serial_test::serial;

#[tokio::test]
#[serial]
async fn lists_the_routes_the_server_answers() {
    request::<App, _, _>(|request, _ctx| async move {
        let page = request.get("/api/docs").await;
        assert_eq!(page.status_code(), 200);
        assert_eq!(page.header("content-type"), "text/html; charset=utf-8");
        assert!(page.text().contains("<code>/api/hitv/browse</code>"));

        let spec = request.get("/api/docs/openapi.json").await.json::<Value>();
        assert_eq!(spec["openapi"], "3.0.3");
        assert!(spec["paths"]["/api/health"]["get"].is_object());
        // Catch-all segments are spelled the OpenAPI way, with their parameter.
        let play = &spec["paths"]["/api/moviebox/play/{id}/{path}"]["get"];
        assert_eq!(play["tags"][0], "moviebox");
        assert_eq!(play["parameters"][1]["name"], "path");
        assert!(spec["paths"]["/auth/login"]["post"].is_object());
    })
    .await;
}

#[tokio::test]
#[serial]
async fn the_old_docs_address_still_lands_on_the_reference() {
    request::<App, _, _>(|request, _ctx| async move {
        let res = request.get("/docs.html").await;
        assert_eq!(res.header("location"), "/api/docs");
    })
    .await;
}
