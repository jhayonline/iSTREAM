//! Typed view of the `settings:` block in `config/<env>.yaml`.

use loco_rs::prelude::*;
use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct Settings {
    /// Where the built web client lives.
    #[serde(default = "default_client_dir")]
    pub client_dir: String,
    /// Require a signed-in admin for the admin API and the `/config` page.
    #[serde(default)]
    pub admin_auth: bool,
    /// Public address of this server, when it sits behind a proxy.
    #[serde(default)]
    pub server_url: String,
    /// TMDB API keys, separated by commas, semicolons or newlines.
    #[serde(default)]
    pub tmdb_api_keys: String,
    #[serde(default = "default_moviebox_host")]
    pub moviebox_host: String,
    #[serde(default)]
    pub moviebox_user_agent: String,
    /// What a scheduler must send to run the notification digest. Empty
    /// means nobody may.
    #[serde(default)]
    pub notification_secret: String,
    /// Let stream lookups ask the engine's providers, which reach out to
    /// the sites they scrape.
    #[serde(default)]
    pub engine_providers: bool,
    /// Allow providers that need a headless Chrome. Each lookup starts a
    /// browser, so this is off unless switched on.
    #[serde(default)]
    pub browser_providers: bool,
    /// The Chrome to run. Empty means the one installed on this machine.
    #[serde(default)]
    pub chrome_path: String,
}

fn default_client_dir() -> String {
    "../client/dist".to_string()
}

fn default_moviebox_host() -> String {
    "moviebox.ph".to_string()
}

impl Settings {
    /// # Errors
    /// When the `settings:` block does not match this struct.
    pub fn from_context(ctx: &AppContext) -> Result<Self> {
        ctx.config.settings::<Self>()
    }
}
