use istream_server::app::App;
use loco_rs::testing::prelude::*;
use serde_json::Value;
use serial_test::serial;

// Only the checks that answer without calling the sports API.
#[tokio::test]
#[serial]
async fn a_fixture_id_on_a_name_route_goes_to_its_own_address() {
    request::<App, _, _>(|request, _ctx| async move {
        for path in [
            "/api/sports-stream/2083387284262473536",
            "/sports-stream/watch-id=2083387284262473536",
            "/api/livetv/2083387284262473536",
            "/api/ppv/streams/2083387284262473536",
        ] {
            let res = request.get(path).await;
            assert_eq!(res.status_code(), 303, "{path}");
            assert_eq!(
                res.header("location"),
                "/api/aisports/play/2083387284262473536",
                "{path}"
            );
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn pay_per_view_events_find_nothing_yet() {
    request::<App, _, _>(|request, _ctx| async move {
        for path in [
            "/api/ppv/streams/some-event",
            "/api/sports-stream/nba/2027-01-01/lakers-celtics",
        ] {
            let body = request.get(path).await.json::<Value>();
            assert_eq!(body["success"], true, "{path}");
            assert_eq!(body["count"], 0, "{path}");
        }
    })
    .await;
}

#[tokio::test]
#[serial]
async fn league_ids_are_numbers() {
    request::<App, _, _>(|request, _ctx| async move {
        let res = request.get("/api/aisports/list/premier-league").await;
        assert_eq!(res.status_code(), 400);
    })
    .await;
}
