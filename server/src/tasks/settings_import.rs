use loco_rs::prelude::*;
use serde_json::Value;

use crate::models::settings;

/// Where the Node server kept what the admin panel saved.
const NODE_OVERRIDES: &str = "utils/user-config.json";

pub struct SettingsImport;
#[async_trait]
impl Task for SettingsImport {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: "settings:import".to_string(),
            detail: "Copy the settings saved by the Node server's admin panel into the database.\nUsage:\ncargo loco task settings:import [file:utils/user-config.json]".to_string(),
        }
    }

    async fn run(&self, app_context: &AppContext, vars: &task::Vars) -> Result<()> {
        let path = vars.cli_arg("file").unwrap_or(NODE_OVERRIDES);
        let text = tokio::fs::read_to_string(path)
            .await
            .map_err(|error| Error::string(&format!("cannot read {path}: {error}")))?;
        let Value::Object(saved) = serde_json::from_str::<Value>(&text)? else {
            return Err(Error::string("the file does not hold a JSON object"));
        };
        // Values are never printed: several of them are credentials.
        let mut names: Vec<&str> = saved.keys().map(String::as_str).collect();
        names.sort_unstable();
        println!("importing {} settings: {}", names.len(), names.join(", "));
        settings::Model::apply_patch(&app_context.db, saved.clone()).await?;
        Ok(())
    }
}
