//! Health, status and the admin panel's configuration API.

use std::time::Instant;

use axum::http::StatusCode;
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use loco_rs::prelude::*;
use serde_json::{json, Map, Value};

use super::guard::Admin;
use crate::{models::settings, views::api};

/// Counters since the server started.
#[derive(Default)]
pub struct Metrics {
    requests: AtomicU64,
    failures: AtomicU64,
    stream_lookups: AtomicU64,
    streams_returned: AtomicU64,
    last_request_ms: AtomicU64,
}

impl Metrics {
    /// Count one answered request.
    pub fn count_request(&self, status: StatusCode) {
        self.requests.fetch_add(1, Ordering::Relaxed);
        if status.is_server_error() {
            self.failures.fetch_add(1, Ordering::Relaxed);
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis());
        self.last_request_ms
            .store(u64::try_from(now).unwrap_or(u64::MAX), Ordering::Relaxed);
    }

    /// Count one stream lookup and the streams it handed out.
    pub fn count_lookup(&self, streams: usize) {
        self.stream_lookups.fetch_add(1, Ordering::Relaxed);
        self.streams_returned
            .fetch_add(streams as u64, Ordering::Relaxed);
    }
}

/// When this process started, registered at boot.
#[derive(Clone, Copy)]
pub struct Started(pub Instant);

#[debug_handler]
async fn health() -> Result<Response> {
    format::json(json!({ "status": "OK", "timestamp": chrono::Utc::now().to_rfc3339() }))
}

#[debug_handler]
async fn status(State(ctx): State<AppContext>) -> Result<Response> {
    let config = settings::Model::merged(&ctx).await?;
    let uptime = ctx
        .shared_store
        .get::<Started>()
        .map_or(0, |started| started.0.elapsed().as_secs());
    let providers: Vec<Value> = settings::Model::providers(&config)
        .into_iter()
        .map(|(_, name, enabled)| json!({ "name": name, "enabled": enabled }))
        .collect();
    api::ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "uptime": uptime,
        "metrics": {},
        "providers": providers,
    }))
}

/// Providers by the key their on/off setting is derived from.
#[debug_handler]
async fn providers(State(ctx): State<AppContext>) -> Result<Response> {
    let config = settings::Model::merged(&ctx).await?;
    let providers: Vec<Value> = settings::Model::providers(&config)
        .into_iter()
        .map(|(key, label, enabled)| json!({ "name": key, "label": label, "enabled": enabled }))
        .collect();
    api::ok(json!({ "providers": providers }))
}

#[debug_handler]
async fn show_config(_admin: Admin, State(ctx): State<AppContext>) -> Result<Response> {
    let merged = settings::Model::merged(&ctx).await?;
    let overrides = settings::Model::overrides(&ctx.db).await?;
    api::ok(json!({
        "merged": merged,
        "override": overrides,
        "schemaVersion": settings::SCHEMA_VERSION,
    }))
}

#[debug_handler]
async fn update_config(
    _admin: Admin,
    State(ctx): State<AppContext>,
    Json(patch): Json<Map<String, Value>>,
) -> Result<Response> {
    settings::Model::apply_patch(&ctx.db, patch).await?;
    api::ok(json!({ "message": "Configuration updated" }))
}

#[debug_handler]
async fn clear_cache(State(ctx): State<AppContext>) -> Result<Response> {
    ctx.cache.clear().await?;
    api::ok(json!({ "message": "Cache cleared" }))
}

/// Settings are read on every request, so there is nothing to restart.
#[debug_handler]
async fn restart(_admin: Admin, State(_ctx): State<AppContext>) -> Result<Response> {
    api::ok(json!({ "message": "Settings apply immediately; no restart needed" }))
}

/// Unknown API paths answer in JSON rather than with the web client's shell.
#[debug_handler]
async fn unknown() -> Result<Response> {
    api::fail(StatusCode::NOT_FOUND, "Not found")
}

#[debug_handler]
async fn metrics(State(ctx): State<AppContext>) -> Result<Response> {
    let Some(metrics) = ctx.shared_store.get::<std::sync::Arc<Metrics>>() else {
        return api::fail(
            StatusCode::SERVICE_UNAVAILABLE,
            "Metrics are not being collected",
        );
    };
    let uptime = ctx
        .shared_store
        .get::<Started>()
        .map_or(0, |started| started.0.elapsed().as_secs());
    let read = |counter: &AtomicU64| counter.load(Ordering::Relaxed);
    api::ok(json!({
        "uptimeSeconds": uptime,
        "requestsTotal": read(&metrics.requests),
        "serverErrors": read(&metrics.failures),
        "lastRequestAt": read(&metrics.last_request_ms),
        "streamRequests": read(&metrics.stream_lookups),
        "streamsReturned": read(&metrics.streams_returned),
    }))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api")
        .add("/health", get(health))
        .add("/metrics", get(metrics))
        .add("/status", get(status))
        .add("/providers", get(providers))
        .add("/config", get(show_config).post(update_config))
        .add("/cache/clear", get(clear_cache).post(clear_cache))
        .add("/restart", post(restart))
        .add("/{*rest}", get(unknown).post(unknown))
}
