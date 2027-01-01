//! Runtime configuration: the defaults from `config/<env>.yaml`, with the
//! admin panel's overrides (one row per key) laid on top.

use loco_rs::prelude::*;
use sea_orm::entity::prelude::*;
use serde_json::{json, Map, Value};

pub use super::_entities::settings::{ActiveModel, Column, Entity, Model};
use crate::data::settings::Settings as Defaults;
pub type Settings = Entity;

pub const SCHEMA_VERSION: u32 = 1;

/// Stream providers: settings key, public name, enabled unless overridden.
pub const PROVIDERS: [(&str, &str, bool); 18] = [
    ("mp4hydra", "Hydra", true),
    ("aisports", "Field", true),
    ("anikai", "anikai", true),
    ("kissasian", "kissasian", true),
    ("kisskh", "Zenith", true),
    ("livesport", "Stadium", true),
    ("livetv", "Arena", true),
    ("moviebox", "Cinema", true),
    ("ppv", "Event", true),
    ("sflix", "Nova", true),
    ("streamed", "Relay", true),
    ("videasy", "videasy", true),
    ("vidrock", "Luna", true),
    ("vidsrc-embed", "Nebula", true),
    ("vidsrc-icu", "Stellar", false),
    ("vidsrc-xyz", "Solar", false),
    ("vidsrccc-playwright", "Vertex", true),
    ("vixsrc", "Aura", true),
];

const FLAGS: [(&str, bool); 5] = [
    ("disableCache", false),
    ("enablePStreamApi", true),
    ("enableProxy", true),
    ("disableUrlValidation", false),
    ("disable4khdhubUrlValidation", false),
];

/// The settings key that switches a provider on or off.
#[must_use]
pub fn provider_flag(provider: &str) -> String {
    let mut chars = provider.chars();
    let head = chars
        .next()
        .map(|c| c.to_ascii_uppercase())
        .unwrap_or_default();
    format!("enable{head}{}Provider", chars.as_str())
}

#[async_trait::async_trait]
impl ActiveModelBehavior for ActiveModel {
    async fn before_save<C>(self, _db: &C, insert: bool) -> std::result::Result<Self, DbErr>
    where
        C: ConnectionTrait,
    {
        if !insert && self.updated_at.is_unchanged() {
            let mut this = self;
            this.updated_at = sea_orm::ActiveValue::Set(chrono::Utc::now().into());
            Ok(this)
        } else {
            Ok(self)
        }
    }
}

impl Model {
    /// What the admin panel has overridden, by key.
    ///
    /// # Errors
    /// When the query fails.
    pub async fn overrides(db: &DatabaseConnection) -> ModelResult<Map<String, Value>> {
        let rows = Entity::find().all(db).await?;
        Ok(rows.into_iter().map(|row| (row.key, row.value)).collect())
    }

    /// The configuration in force: defaults with overrides applied.
    ///
    /// # Errors
    /// When the `settings:` block is malformed or the query fails.
    pub async fn merged(ctx: &AppContext) -> Result<Map<String, Value>> {
        let mut config = defaults(&Defaults::from_context(ctx)?, ctx.config.server.port);
        config.extend(Self::overrides(&ctx.db).await?);
        normalise(&mut config);
        Ok(config)
    }

    /// Apply a patch from the admin panel: a `null` value removes the
    /// override, anything else replaces it.
    ///
    /// # Errors
    /// When a query fails; nothing is applied in that case.
    pub async fn apply_patch(
        db: &DatabaseConnection,
        patch: Map<String, Value>,
    ) -> ModelResult<()> {
        let txn = db.begin().await?;
        for (key, value) in patch {
            let existing = Entity::find()
                .filter(Column::Key.eq(key.as_str()))
                .one(&txn)
                .await?;
            match (existing, value) {
                (Some(row), Value::Null) => {
                    row.delete(&txn).await?;
                }
                (None, Value::Null) => {}
                (Some(row), value) => {
                    let mut row = row.into_active_model();
                    row.value = ActiveValue::Set(value);
                    row.update(&txn).await?;
                }
                (None, value) => {
                    ActiveModel {
                        key: ActiveValue::Set(key),
                        value: ActiveValue::Set(value),
                        ..Default::default()
                    }
                    .insert(&txn)
                    .await?;
                }
            }
        }
        txn.commit().await?;
        Ok(())
    }

    /// Which providers are switched on, as `(key, public name, enabled)`.
    #[must_use]
    pub fn providers(config: &Map<String, Value>) -> Vec<(&'static str, &'static str, bool)> {
        PROVIDERS
            .iter()
            .map(|(key, name, default)| {
                let enabled = config
                    .get(&provider_flag(key))
                    .and_then(Value::as_bool)
                    .unwrap_or(*default);
                (*key, *name, enabled)
            })
            .collect()
    }
}

fn defaults(settings: &Defaults, port: i32) -> Map<String, Value> {
    let text = |value: &str| {
        if value.is_empty() {
            Value::Null
        } else {
            Value::from(value)
        }
    };
    let mut config = Map::new();
    config.insert("port".into(), port.into());
    config.insert("configVersion".into(), SCHEMA_VERSION.into());
    config.insert("defaultRegion".into(), Value::Null);
    config.insert("defaultProviders".into(), json!([]));
    config.insert("minQualitiesRaw".into(), Value::Null);
    config.insert("excludeCodecsRaw".into(), Value::Null);
    config.insert("tmdbApiKeys".into(), settings.tmdb_api_keys.as_str().into());
    config.insert("febboxCookies".into(), json!([]));
    config.insert("sflixCookie".into(), Value::Null);
    config.insert("sflixUserAgent".into(), Value::Null);
    config.insert(
        "movieboxHost".into(),
        settings.moviebox_host.as_str().into(),
    );
    config.insert(
        "movieboxUserAgent".into(),
        text(&settings.moviebox_user_agent),
    );
    config.insert("movieboxProxyUrl".into(), Value::Null);
    config.insert("serverUrl".into(), text(&settings.server_url));
    config.insert("proxyList".into(), json!([]));
    config.insert("showboxCacheDir".into(), Value::Null);
    for (flag, default) in FLAGS {
        config.insert(flag.into(), default.into());
    }
    for (key, _, default) in PROVIDERS {
        config.insert(provider_flag(key), default.into());
    }
    config
}

/// Bring values the panel may send as text into their real shape, and add
/// the views derived from the raw quality and codec rules.
fn normalise(config: &mut Map<String, Value>) {
    for value in config.values_mut() {
        match value.as_str() {
            Some("true") => *value = true.into(),
            Some("false") => *value = false.into(),
            _ => {}
        }
    }
    for key in ["tmdbApiKeys", "febboxCookies"] {
        let entries: Vec<String> = match config.get(key) {
            Some(Value::String(text)) => text.split([',', ';', '\n']).map(str::to_string).collect(),
            Some(Value::Array(entries)) => entries
                .iter()
                .filter_map(|entry| entry.as_str().map(str::to_string))
                .collect(),
            _ => Vec::new(),
        };
        let mut unique: Vec<String> = Vec::new();
        for entry in entries {
            let entry = entry.trim().to_string();
            if !entry.is_empty() && !unique.contains(&entry) {
                unique.push(entry);
            }
        }
        config.insert(key.into(), unique.into());
    }
    let parsed = |raw: Option<&Value>, wrap: bool| match raw.and_then(Value::as_str).map(str::trim)
    {
        Some(text) if text.starts_with('{') || text.starts_with('[') => {
            serde_json::from_str(text).unwrap_or(Value::Null)
        }
        Some(text) if wrap && !text.is_empty() => json!({ "default": text }),
        _ => Value::Null,
    };
    let qualities = parsed(config.get("minQualitiesRaw"), true);
    let codecs = parsed(config.get("excludeCodecsRaw"), false);
    config.insert("minQualities".into(), qualities);
    config.insert("excludeCodecs".into(), codecs);
}
