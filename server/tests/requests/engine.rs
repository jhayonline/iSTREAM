use istream_server::app::App;
use loco_rs::testing::prelude::*;
use serde_json::Value;
use serial_test::serial;

// These routes are answered by the stream engine's own router. None of
// them reaches outside this machine.

#[tokio::test]
#[serial]
async fn engine_routes_answer_beside_the_loco_ones() {
    request::<App, _, _>(|request, _ctx| async move {
        let alive = request.get("/health").await;
        assert_eq!(alive.status_code(), 200);
        assert!(alive.text().contains("Alive"));

        let version: Value = request.get("/health/version").await.json();
        assert_eq!(version["service"], "istream-engine");

        assert_eq!(request.get("/metrics").await.status_code(), 200);

        // The Loco health route is still the Loco one.
        let health: Value = request.get("/api/health").await.json();
        assert_eq!(health["status"], "OK");

        // An address in an engine-only group that no route matches.
        assert_eq!(
            request.get("/api/anime/no-such-route").await.status_code(),
            404
        );
    })
    .await;
}

#[tokio::test]
#[serial]
async fn engine_proxy_refuses_addresses_on_this_machine() {
    request::<App, _, _>(|request, _ctx| async move {
        for path in ["/m3u8-proxy", "/ts-proxy", "/sub-proxy"] {
            let refused = request
                .get(&format!(
                    "{path}?url=http%3A%2F%2F127.0.0.1%3A5150%2Fapi%2Fconfig&mode=url"
                ))
                .await;
            assert!(
                refused.status_code().is_client_error(),
                "{path} answered {}",
                refused.status_code()
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn engine_proxy_refuses_links_it_did_not_sign() {
    request::<App, _, _>(|request, _ctx| async move {
        let forged = request
            .get("/m3u8-proxy?url=https%3A%2F%2Fexample.com%2Fa.m3u8&expires=99999999999999&h_token=forged")
            .await;
        assert!(forged.status_code().is_client_error(), "answered {}", forged.status_code());
    })
    .await;
}
