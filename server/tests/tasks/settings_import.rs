use istream_server::{app::App, models::settings};
use loco_rs::{boot::run_task, task, testing::prelude::*};
use serial_test::serial;

#[tokio::test]
#[serial]
async fn copies_saved_settings_into_the_database() {
    let boot = boot_test::<App>().await.unwrap();
    let file = std::env::temp_dir().join("istream-settings-import-test.json");
    std::fs::write(
        &file,
        r#"{"enableProxy":"false","minQualitiesDefault":"720p"}"#,
    )
    .unwrap();

    let vars = task::Vars::from_cli_args(vec![("file".to_string(), file.display().to_string())]);
    run_task::<App>(
        &boot.app_context,
        Some(&"settings:import".to_string()),
        &vars,
    )
    .await
    .unwrap();
    std::fs::remove_file(&file).ok();

    let saved = settings::Model::overrides(&boot.app_context.db)
        .await
        .unwrap();
    assert_eq!(saved["enableProxy"], "false");
    assert_eq!(saved["minQualitiesDefault"], "720p");
    // What the server acts on is the normalised form.
    let merged = settings::Model::merged(&boot.app_context).await.unwrap();
    assert_eq!(merged["enableProxy"], false);
}

#[tokio::test]
#[serial]
async fn says_when_the_file_is_missing() {
    let boot = boot_test::<App>().await.unwrap();
    let vars = task::Vars::from_cli_args(vec![(
        "file".to_string(),
        "/nonexistent/settings.json".to_string(),
    )]);
    assert!(run_task::<App>(
        &boot.app_context,
        Some(&"settings:import".to_string()),
        &vars
    )
    .await
    .is_err());
}
