use istream_server::app::App;
use loco_rs::testing::prelude::*;
use serial_test::serial;

#[tokio::test]
#[serial]
async fn old_page_addresses_redirect() {
    request::<App, _, _>(|request, _ctx| async move {
        for (from, to) in [
            ("/config.html", "/config"),
            ("/player.html", "/player"),
            ("/test-player.html", "/test-player"),
            ("/docs.html", "/api/docs"),
        ] {
            let res = request.get(from).await;
            assert_eq!(res.status_code(), 303, "{from}");
            assert_eq!(res.header("location"), to, "{from}");
        }
    })
    .await;
}
