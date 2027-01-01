//! Sports fixtures, and the streams of a fixture found by id or by name.

use std::time::Instant;

use axum::{
    http::{HeaderMap, StatusCode},
    response::Redirect,
};
use loco_rs::prelude::*;
use regex::Regex;
use serde_json::{json, Map, Value};

use super::moviebox::{number, text, upstream, Params};
use crate::{
    browser::Chrome,
    models::settings::provider_flag,
    sources::{live_embeds, livetv, sports},
    streams::{filters, proxy},
    views::api,
};

/// Which route a lookup came in on; they differ in who gets asked.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// `/api/aisports/play/{id}`
    Fixture,
    /// `/api/ppv/streams/…`
    PayPerView,
    /// `/api/sports-stream/…` and `/api/livetv/…`
    Any,
}

/// A fixture id given on its own or inside a longer name.
fn fixture_id(name: &str) -> Option<String> {
    if sports::is_match_id(name) {
        return Some(name.to_string());
    }
    let found = Regex::new(r"id=(\d{15,})").ok()?.captures(name)?;
    Some(found[1].to_string())
}

/// Pay-per-view events are addressed as `league/2027-01-01/home-away`.
fn is_pay_per_view(name: &str) -> bool {
    Regex::new(r"(?i)^[a-z0-9-]+/\d{4}-\d{2}-\d{2}/[a-z0-9-]+$").is_ok_and(|re| re.is_match(name))
}

/// Streams for a fixture, from every sports provider ported so far.
///
/// # Errors
/// When settings cannot be read or a proxy URL cannot be signed.
pub async fn lookup(
    ctx: &AppContext,
    headers: &HeaderMap,
    name: &str,
    via: Via,
) -> Result<Response> {
    let name = name.trim_matches('/');
    if name.is_empty() {
        return api::fail(StatusCode::BAD_REQUEST, "Match name required");
    }
    if via != Via::Fixture {
        if let Some(id) = fixture_id(name) {
            return Ok(Redirect::to(&format!("/api/aisports/play/{id}")).into_response());
        }
    }
    let up = upstream(ctx).await?;
    let enabled = |key: &str| {
        up.config
            .get(&provider_flag(key))
            .and_then(Value::as_bool)
            .unwrap_or(true)
    };
    let mut timings = Map::new();
    let mut found: Vec<Value> = Vec::new();

    if via != Via::PayPerView && !is_pay_per_view(name) && enabled("aisports") {
        let started = Instant::now();
        found.extend(sports::streams(up.client.http(), name).await);
        timings.insert("Field".into(), json!(started.elapsed().as_millis() as u64));
    }
    // Fixture ids belong to the provider above; the schedule is searched by name.
    if via == Via::Any && !is_pay_per_view(name) && !sports::is_match_id(name) && enabled("livetv")
    {
        let started = Instant::now();
        let outside = proxy::Fetcher::from_context(ctx)?;
        found.extend(livetv::streams(up.client.http(), &outside.0, name).await);
        timings.insert("Arena".into(), json!(started.elapsed().as_millis() as u64));
    }

    // The rest open a browser per broadcast, so they are asked only when
    // they are the natural source or nothing cheaper has answered.
    let chrome = Chrome::from_context(ctx)?;
    if chrome.enabled() {
        let http = up.client.http();
        if (via == Via::PayPerView || is_pay_per_view(name)) && enabled("ppv") {
            let started = Instant::now();
            found.extend(live_embeds::pay_per_view(http, &chrome, name).await);
            timings.insert("Event".into(), json!(started.elapsed().as_millis() as u64));
        }
        let by_name = via == Via::Any && !is_pay_per_view(name) && !sports::is_match_id(name);
        if by_name && found.is_empty() && enabled("streamed") {
            let started = Instant::now();
            found.extend(live_embeds::streamed(http, &chrome, name).await);
            timings.insert("Relay".into(), json!(started.elapsed().as_millis() as u64));
        }
        if by_name && found.is_empty() && enabled("livesport") {
            let started = Instant::now();
            found.extend(live_embeds::livesport(&chrome, name).await);
            timings.insert(
                "Stadium".into(),
                json!(started.elapsed().as_millis() as u64),
            );
        }
    }

    let mut streams = filters::apply(found, &up.config);
    if proxy::enabled(&up.config) {
        streams = proxy::wrap(ctx, streams, &proxy::server_url(&up.config, headers))?;
    }
    api::ok(
        json!({ "matchName": name, "count": streams.len(), "providerTimings": timings, "streams": streams }),
    )
}

#[debug_handler]
async fn leagues(State(ctx): State<AppContext>) -> Result<Response> {
    let up = upstream(&ctx).await?;
    match sports::leagues(up.client.http()).await {
        Ok(list) => api::ok(json!({ "list": list })),
        Err(error) => api::upstream(error),
    }
}

async fn fixtures(
    ctx: AppContext,
    league_id: &str,
    params: &std::collections::HashMap<String, String>,
) -> Result<Response> {
    if !league_id.chars().all(|c| c.is_ascii_digit()) {
        return api::fail(StatusCode::BAD_REQUEST, "League id must be a number");
    }
    let up = upstream(&ctx).await?;
    let (status, sport) = (text(params, "status"), text(params, "type"));
    match sports::match_list(
        up.client.http(),
        league_id,
        status.as_deref(),
        sport.as_deref(),
    )
    .await
    {
        Ok(data) if data.is_object() => api::ok(data),
        Ok(_) => api::ok(json!({ "list": [] })),
        Err(error) => api::upstream(error),
    }
}

#[debug_handler]
async fn all_fixtures(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    fixtures(ctx, "0", &params).await
}

#[debug_handler]
async fn league_fixtures(
    State(ctx): State<AppContext>,
    Path(league_id): Path<String>,
    Query(params): Params,
) -> Result<Response> {
    fixtures(ctx, &league_id, &params).await
}

#[debug_handler]
async fn flow(
    State(ctx): State<AppContext>,
    Path(id): Path<String>,
    Query(params): Params,
) -> Result<Response> {
    let up = upstream(&ctx).await?;
    let last_sort = text(&params, "lastSort").unwrap_or_else(|| "0".to_string());
    match sports::flow(
        up.client.http(),
        &id,
        number(&params, "pageSize").unwrap_or(30),
        &last_sort,
    )
    .await
    {
        Ok(data) if data.is_object() => api::ok(data),
        Ok(_) => api::ok(json!({ "list": [] })),
        Err(error) => api::upstream(error),
    }
}

#[debug_handler]
async fn play(
    State(ctx): State<AppContext>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    lookup(&ctx, &headers, &id, Via::Fixture).await
}

#[debug_handler]
async fn pay_per_view(
    State(ctx): State<AppContext>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    lookup(&ctx, &headers, &name, Via::PayPerView).await
}

#[debug_handler]
async fn by_name(
    State(ctx): State<AppContext>,
    Path(name): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    lookup(&ctx, &headers, &name, Via::Any).await
}

pub fn routes() -> Routes {
    Routes::new()
        .add("/api/aisports/leagues", get(leagues))
        .add("/api/aisports/list", get(all_fixtures))
        .add("/api/aisports/list/{league_id}", get(league_fixtures))
        .add("/api/aisports/flow/{id}", get(flow))
        .add("/api/aisports/play/{id}", get(play))
        .add("/api/ppv/streams/{*name}", get(pay_per_view))
        .add("/api/sports-stream/{*name}", get(by_name))
        // The address older players still use.
        .add("/sports-stream/{*name}", get(by_name))
}
