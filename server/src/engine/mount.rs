//! How the engine is attached to the Loco app.
//!
//! The engine keeps its own router, state and middleware. Requests for the
//! routes only it serves are handed to that router whole; everything else
//! stays with the Loco controllers. Its provider registry is also offered
//! to the Loco stream lookups through [`Engine::provider_streams`].

use std::{sync::Arc, time::Instant};

use axum::{body::Body, extract::Request, response::Response, Router};
use loco_rs::prelude::*;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use tokio::sync::OnceCell;
use tower::ServiceExt;

use super::{
    clients::tmdb::TmdbNormalizedInfo,
    config::AppConfig,
    providers::{dispatch::fetch_from_providers, registry::ProviderRegistry},
    state::{build_router, build_state, AppState},
};
use crate::{data::settings::Settings, models::settings::provider_flag};

/// Route groups that only the engine serves.
const OWNED_PREFIXES: [&str; 9] = [
    "/api/anime/",
    "/api/drama/",
    "/api/download/",
    "/api/sports/",
    "/api/warm/",
    "/api/streams/luna/",
    "/api/streams/xyra/",
    "/api/streams/animexin/",
    "/api/streams/animekill/",
];

/// Single routes that only the engine serves, in areas it shares with the
/// Loco controllers.
const OWNED_PATHS: [&str; 19] = [
    "/health",
    "/health/version",
    "/metrics",
    "/api/proxy",
    "/storage/enc.key",
    "/api/auth/token",
    "/api/moviebox/detail",
    "/api/tmdb/home",
    "/api/tmdb/discover",
    "/api/tmdb/movie/top-rated",
    "/api/tmdb/tv/top-rated",
    "/api/tmdb/tv/on-the-air",
    "/api/aisports/latest",
    "/api/aisports/league-tabs",
    "/api/aisports/matches",
    "/api/aisports/matches/grouped",
    "/api/aisports/matches/live",
    "/api/aisports/matches/filter-tabs",
    "/api/aisports/home",
];

const PROXY_PATHS: [&str; 3] = ["/m3u8-proxy", "/ts-proxy", "/sub-proxy"];

/// Providers that find a title by its id alone. The rest search by name and
/// are only asked when the name is known.
const BY_ID: [&str; 7] = [
    "lordflix",
    "notorrent",
    "streamhub",
    "vidlink",
    "vidsrc-embed",
    "vidzee",
    "vixsrc",
];

/// Whether a request belongs to the engine's router.
///
/// Both proxies answer on the same three paths. The engine's links carry
/// the target in a `url` parameter; the Loco proxy's carry only a token.
#[must_use]
pub fn owns(path: &str, query: Option<&str>) -> bool {
    let path = if path.len() > 1 {
        path.trim_end_matches('/')
    } else {
        path
    };
    if PROXY_PATHS.contains(&path) {
        return query.is_some_and(|query| query.split('&').any(|pair| pair.starts_with("url=")));
    }
    OWNED_PATHS.contains(&path)
        || path.starts_with("/api/aisports/detail/")
        || OWNED_PREFIXES.iter().any(|prefix| path.starts_with(prefix))
}

struct Built {
    state: AppState,
    router: Router,
}

/// The engine, built the first time something needs it.
pub struct Engine {
    config: AppConfig,
    providers: bool,
    built: OnceCell<Built>,
}

/// What a title lookup needs to know about the title.
pub struct Wanted<'a> {
    pub kind: &'a str,
    pub tmdb_id: &'a str,
    pub imdb_id: Option<&'a str>,
    pub title: Option<&'a str>,
    pub year: Option<u32>,
    pub season: u32,
    pub episode: u32,
}

impl Engine {
    /// Settings come from this app's configuration, not the engine's old
    /// environment defaults: links are signed with this app's secret.
    ///
    /// # Errors
    /// When the `settings:` block cannot be read.
    pub fn new(ctx: &AppContext) -> Result<Self> {
        let settings = Settings::from_context(ctx)?;
        let mut config = AppConfig::from_env();
        let secret = ctx.config.get_jwt_config()?.secret.clone();
        config.kkey = hex::encode(Sha256::digest(format!("stream-links:{secret}")));
        config.secret = secret;
        config.proxy_base_url = if settings.server_url.trim().is_empty() {
            ctx.config.server.full_url()
        } else {
            settings.server_url.trim().trim_end_matches('/').to_string()
        };
        if config.tmdb_api_keys.is_empty() {
            config.tmdb_api_keys = settings
                .tmdb_api_keys
                .split([',', ';', '\n'])
                .map(str::trim)
                .filter(|key| !key.is_empty())
                .map(str::to_string)
                .collect();
        }
        Ok(Self {
            config,
            providers: settings.engine_providers,
            built: OnceCell::new(),
        })
    }

    /// The instance registered at boot.
    ///
    /// # Errors
    /// When the app booted without registering it.
    pub fn from_context(ctx: &AppContext) -> Result<Arc<Self>> {
        ctx.shared_store
            .get::<Arc<Self>>()
            .ok_or_else(|| Error::string("the engine is not registered"))
    }

    /// Whether stream lookups may ask the engine's providers.
    #[must_use]
    pub fn providers_enabled(&self) -> bool {
        self.providers
    }

    async fn built(&self) -> &Built {
        self.built
            .get_or_init(|| async {
                let state = build_state(&self.config).await;
                let router = build_router(state.clone());
                Built { state, router }
            })
            .await
    }

    /// The engine's shared state: its clients, caches and registry.
    pub async fn state(&self) -> &AppState {
        &self.built().await.state
    }

    /// Answer a request with the engine's own router.
    pub async fn serve(&self, request: Request<Body>) -> Response {
        let router = self.built().await.router.clone();
        match router.oneshot(request).await {
            Ok(response) => response,
            Err(never) => match never {},
        }
    }

    /// Ask the engine's providers for a title. `config` is this app's merged
    /// settings: a provider switched off there is not asked. Returns the
    /// streams and how long each provider took.
    pub async fn provider_streams(
        &self,
        config: &Map<String, Value>,
        wanted: &Wanted<'_>,
    ) -> (Vec<Value>, Map<String, Value>) {
        let state = self.state().await;
        let enabled = |name: &str| {
            config
                .get(&provider_flag(name))
                .and_then(Value::as_bool)
                .unwrap_or(true)
        };
        let mut registry = ProviderRegistry::new(state.registry.circuit_breaker().clone());
        for provider in state.registry.list_all_arc() {
            let name = provider.real_name();
            // MovieBox is asked by the Loco lookup itself.
            let usable = name != "moviebox"
                && enabled(name)
                && (wanted.title.is_some() || BY_ID.contains(&name));
            if usable {
                registry.register(provider);
            }
        }
        let info = TmdbNormalizedInfo {
            id: wanted.tmdb_id.parse().unwrap_or(0),
            title: wanted.title.unwrap_or_default().to_string(),
            overview: None,
            poster_path: None,
            backdrop_path: None,
            release_date: None,
            year: wanted.year,
            rating: None,
            imdb_id: wanted.imdb_id.map(str::to_string),
        };
        let started = Instant::now();
        let (streams, timings) = fetch_from_providers(
            Arc::new(registry),
            state.metrics.clone(),
            &info,
            wanted.kind,
            wanted.season.max(1),
            wanted.episode.max(1),
            false,
            3,
            state.config.slow_deadline(),
        )
        .await;
        tracing::debug!(found = streams.len(), took = ?started.elapsed(), "engine providers answered");

        let mut seen = std::collections::HashSet::new();
        let streams = streams
            .into_iter()
            .filter(|stream| seen.insert(stream.url.clone()))
            .filter_map(|stream| serde_json::to_value(stream).ok())
            .collect();
        let timings = timings
            .into_iter()
            .map(|timing| (timing.provider, json!(timing.elapsed_ms)))
            .collect();
        (streams, timings)
    }
}

#[cfg(test)]
mod tests {
    use super::owns;

    #[test]
    fn takes_only_the_routes_the_engine_alone_serves() {
        assert!(owns("/api/anime/home", None));
        assert!(owns("/api/drama/kisskh/search", Some("q=x")));
        assert!(owns("/api/aisports/detail/123", None));
        assert!(owns("/api/tmdb/discover/", None));
        assert!(owns("/health", None));
        assert!(!owns("/api/health", None));
        assert!(!owns("/api/hitv/browse", None));
        assert!(!owns("/api/moviebox/home", None));
        assert!(!owns("/api/aisports/leagues", None));
        assert!(!owns("/api/streams/movie/1", None));
        assert!(!owns("/", None));
    }

    #[test]
    fn splits_the_proxy_paths_by_link_format() {
        assert!(owns(
            "/m3u8-proxy",
            Some("url=https%3A%2F%2Fa.example%2Fx.m3u8&expires=1&h_token=abc")
        ));
        assert!(!owns("/m3u8-proxy", Some("h_token=abc")));
        assert!(!owns("/ts-proxy", None));
    }
}
