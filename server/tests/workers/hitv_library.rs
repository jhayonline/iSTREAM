use istream_server::{app::App, workers::hitv_library};
use loco_rs::testing::prelude::*;
use serial_test::serial;

// The crawl itself talks to the upstream API for minutes, so only its
// bookkeeping is checked here.
#[tokio::test]
#[serial]
async fn only_one_crawl_is_claimed_at_a_time() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    assert!(hitv_library::cached(ctx).await.unwrap().is_empty());
    assert!(hitv_library::claim_build(ctx).await.unwrap());
    assert!(!hitv_library::claim_build(ctx).await.unwrap());
}
