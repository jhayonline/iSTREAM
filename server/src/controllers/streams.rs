//! Streams for a title known by its TMDB id, gathered from every enabled
//! provider that has been ported to this server.

use std::time::Instant;

use axum::http::{HeaderMap, StatusCode};
use loco_rs::prelude::*;
use serde_json::{json, Map, Value};

use super::moviebox::{number, upstream, Params, Upstream};
use super::system::Metrics;
use crate::{
    browser::Chrome,
    engine::mount::{self as engine, Engine},
    models::settings::provider_flag,
    sources::{
        anikai,
        embeds::{self, Title, EMBEDS},
        kissasian, kisskh, tmdb,
    },
    streams::{cache, filters, proxy},
    views::api,
};

/// What the player asked to watch.
pub struct Wanted {
    pub kind: String,
    pub tmdb_id: String,
    pub season: u32,
    pub episode: u32,
}

impl Wanted {
    pub fn is_movie(&self) -> bool {
        self.kind == "movie"
    }

    pub fn tmdb_kind(&self) -> &'static str {
        if self.is_movie() {
            "movie"
        } else {
            "tv"
        }
    }
}

fn provider_enabled(config: &Map<String, Value>, key: &str) -> bool {
    config
        .get(&provider_flag(key))
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

/// Filter, then wrap in the proxy when that is switched on.
pub fn present(
    ctx: &AppContext,
    up: &Upstream,
    headers: &HeaderMap,
    streams: Vec<Value>,
) -> Result<Vec<Value>> {
    let streams = filters::apply(streams, &up.config);
    if let Some(metrics) = ctx.shared_store.get::<std::sync::Arc<Metrics>>() {
        metrics.count_lookup(streams.len());
    }
    if proxy::enabled(&up.config) {
        proxy::wrap(ctx, streams, &proxy::server_url(&up.config, headers))
    } else {
        Ok(streams)
    }
}

pub struct Found {
    pub streams: Vec<Value>,
    pub imdb_id: Option<String>,
    timings: Map<String, Value>,
    from_cache: bool,
}

/// Ask each ported provider for the title. Providers look titles up by
/// name, which comes from TMDB, so without a TMDB key nothing can be found.
pub async fn gather(
    ctx: &AppContext,
    up: &Upstream,
    wanted: &Wanted,
    fresh: bool,
) -> Result<Found> {
    let http = up.client.http();
    let api_key = up
        .config
        .get("tmdbApiKeys")
        .and_then(|keys| keys[0].as_str());
    let imdb_id = match api_key {
        Some(key) => tmdb::imdb_id(http, key, wanted.tmdb_kind(), &wanted.tmdb_id).await,
        None => None,
    };
    let mut found = Found {
        streams: Vec::new(),
        imdb_id,
        timings: Map::new(),
        from_cache: false,
    };

    if !fresh {
        let cached = cache::get(
            ctx,
            &wanted.kind,
            &wanted.tmdb_id,
            wanted.season,
            wanted.episode,
        )
        .await?;
        if !cached.is_empty() {
            found.streams = cached;
            found.from_cache = true;
            return Ok(found);
        }
    }
    let (title, year) = match api_key {
        Some(key) => tmdb::details(http, key, wanted.tmdb_kind(), &wanted.tmdb_id)
            .await
            .map(|details| tmdb::title_and_year(&details))
            .unwrap_or_default(),
        None => (None, None),
    };

    // Embeds are addressed by id and opened in a browser, so they run
    // alongside the title search below and need no TMDB key.
    let chrome = Chrome::from_context(ctx)?;
    let embed_title = Title {
        tmdb_id: &wanted.tmdb_id,
        imdb_id: found.imdb_id.as_deref(),
        movie: wanted.is_movie(),
        season: wanted.season,
        episode: wanted.episode,
    };
    let by_browser = browser_streams(&chrome, &up.config, &embed_title);
    let by_title = async {
        let mut streams = Vec::new();
        let mut timing = None;
        if let (Some(title), true) = (&title, provider_enabled(&up.config, "moviebox")) {
            let started = Instant::now();
            let (kind, season, episode) = if wanted.is_movie() {
                (1, 0, 0)
            } else {
                (2, wanted.season.max(1), wanted.episode.max(1))
            };
            if let Some((id, path)) = up.client.find_title(&up.options, title, kind).await {
                streams = up
                    .client
                    .stream_list(&up.options, "Cinema", &id, &path, season, episode)
                    .await;
            }
            timing = Some(started.elapsed().as_millis() as u64);
        }
        (streams, timing)
    };
    // The engine's providers work over plain HTTP. Those that go by id are
    // asked even when the title is unknown.
    let engine = Engine::from_context(ctx)?;
    let by_engine = async {
        if !engine.providers_enabled() {
            return (Vec::new(), Map::new());
        }
        let wanted = engine::Wanted {
            kind: wanted.tmdb_kind(),
            tmdb_id: &wanted.tmdb_id,
            imdb_id: found.imdb_id.as_deref(),
            title: title.as_deref(),
            year: year.as_deref().and_then(|year| year.parse().ok()),
            season: wanted.season,
            episode: wanted.episode,
        };
        engine.provider_streams(&up.config, &wanted).await
    };
    let ((streams, timing), embedded, (engine_streams, engine_timings)) =
        tokio::join!(by_title, by_browser, by_engine);
    found.streams.extend(engine_streams);
    found.timings.extend(engine_timings);
    found.streams.extend(streams);
    if let Some(timing) = timing {
        found.timings.insert("moviebox".into(), json!(timing));
    }
    for (key, streams, took) in embedded {
        found.streams.extend(streams);
        found.timings.insert(key.into(), json!(took));
    }
    if !found.streams.is_empty() {
        cache::add(
            ctx,
            &wanted.kind,
            &wanted.tmdb_id,
            wanted.season,
            wanted.episode,
            &found.streams,
        )
        .await?;
    }
    Ok(found)
}

/// Run one lookup and note how long it took.
async fn timed<'a>(
    key: &'static str,
    lookup: futures::future::BoxFuture<'a, Vec<Value>>,
) -> (&'static str, Vec<Value>, u64) {
    let started = Instant::now();
    let streams = lookup.await;
    (key, streams, started.elapsed().as_millis() as u64)
}

/// Ask every enabled browser-driven embed at once. Each answer comes back
/// with the provider's settings name and how long it took.
async fn browser_streams(
    chrome: &Chrome,
    config: &Map<String, Value>,
    title: &Title<'_>,
) -> Vec<(&'static str, Vec<Value>, u64)> {
    if !chrome.enabled() {
        return Vec::new();
    }
    // Two of these ship switched off; the rest are on unless turned off.
    let on = |key: &str, default: bool| {
        config
            .get(&provider_flag(key))
            .and_then(Value::as_bool)
            .unwrap_or(default)
    };
    let mut lookups = Vec::new();
    for embed in &EMBEDS {
        let default = !matches!(embed.key, "vidsrc-icu" | "vidsrc-xyz");
        if on(embed.key, default) {
            lookups.push(timed(embed.key, Box::pin(embed.streams(chrome, title))));
        }
    }
    if on("vidrock", true) {
        lookups.push(timed("vidrock", Box::pin(embeds::vidrock(chrome, title))));
    }
    futures::future::join_all(lookups).await
}

fn wanted(
    kind: String,
    tmdb_id: String,
    params: &std::collections::HashMap<String, String>,
) -> Option<Wanted> {
    matches!(kind.as_str(), "movie" | "series" | "tv").then(|| Wanted {
        kind,
        tmdb_id,
        season: number(params, "season").unwrap_or(0),
        episode: number(params, "episode").unwrap_or(0),
    })
}

fn is_fresh(params: &std::collections::HashMap<String, String>) -> bool {
    params.get("nocache").is_some_and(|flag| flag == "1")
}

#[debug_handler]
async fn title(
    State(ctx): State<AppContext>,
    Path((kind, tmdb_id)): Path<(String, String)>,
    Query(params): Params,
    headers: HeaderMap,
) -> Result<Response> {
    let Some(wanted) = wanted(kind, tmdb_id, &params) else {
        return api::fail(StatusCode::BAD_REQUEST, "INVALID_TYPE");
    };
    let started = Instant::now();
    let up = upstream(&ctx).await?;
    let found = gather(&ctx, &up, &wanted, is_fresh(&params)).await?;
    let streams = present(&ctx, &up, &headers, found.streams)?;
    let mut reply = json!({
        "tmdbId": wanted.tmdb_id,
        "imdbId": found.imdb_id,
        "count": streams.len(),
        "streams": streams,
    });
    if found.from_cache {
        reply["fromCache"] = true.into();
    } else {
        reply["providerTimings"] = found.timings.into();
        reply["totalDurationMs"] = json!(started.elapsed().as_millis() as u64);
        reply["status"] = "Complete".into();
    }
    api::ok(reply)
}

fn event(name: &str, data: &Value) -> String {
    format!("event: {name}\ndata: {data}\n\n")
}

/// The same lookup as a stream of server-sent events: one per provider, then
/// `done`.
#[debug_handler]
async fn live(
    State(ctx): State<AppContext>,
    Path((kind, tmdb_id)): Path<(String, String)>,
    Query(params): Params,
    headers: HeaderMap,
) -> Result<Response> {
    let Some(wanted) = wanted(kind, tmdb_id, &params) else {
        return api::fail(StatusCode::BAD_REQUEST, "INVALID_TYPE");
    };
    let up = upstream(&ctx).await?;
    let found = gather(&ctx, &up, &wanted, is_fresh(&params)).await?;
    let (from_cache, timings) = (found.from_cache, found.timings);
    let streams = present(&ctx, &up, &headers, found.streams)?;
    let total = streams.len();

    let mut body = String::new();
    if from_cache {
        body.push_str(&event(
            "cached",
            &json!({ "streams": streams, "count": total, "cached": true }),
        ));
    } else if total > 0 {
        // Streams carry the public name of the provider that found them.
        let mut groups: Vec<(String, Vec<Value>)> = Vec::new();
        for stream in streams {
            let name = stream["provider"].as_str().unwrap_or("Unknown").to_string();
            match groups.iter_mut().find(|(known, _)| *known == name) {
                Some((_, group)) => group.push(stream),
                None => groups.push((name, vec![stream])),
            }
        }
        let elapsed = timings
            .values()
            .filter_map(Value::as_u64)
            .max()
            .unwrap_or(0);
        for (provider, group) in groups {
            let data = json!({ "provider": provider, "count": group.len(), "streams": group, "elapsed_ms": elapsed });
            body.push_str(&event("provider", &data));
        }
    }
    body.push_str(&event(
        "done",
        &json!({ "total": total, "cached": from_cache }),
    ));
    events(body)
}

/// Drama streams by TMDB id came from KissKH alone, which is not available
/// on this server yet.
/// Drama episodes, found by title on the drama sites.
#[debug_handler]
async fn drama(
    State(ctx): State<AppContext>,
    Path((_kind, tmdb_id)): Path<(String, String)>,
    Query(params): Params,
    headers: HeaderMap,
) -> Result<Response> {
    let up = upstream(&ctx).await?;
    let chrome = Chrome::from_context(&ctx)?;
    let mut timings = Map::new();
    let mut found: Vec<Value> = Vec::new();
    let api_key = up
        .config
        .get("tmdbApiKeys")
        .and_then(|keys| keys[0].as_str());

    if let (Some(key), true) = (api_key, chrome.enabled()) {
        let http = up.client.http();
        let title = tmdb::details(http, key, "tv", &tmdb_id)
            .await
            .ok()
            .and_then(|details| tmdb::title_and_year(&details).0);
        if let Some(title) = title {
            let season = number(&params, "season").unwrap_or(1);
            let episode = number(&params, "episode").unwrap_or(1).max(1);
            let zenith = async {
                let started = Instant::now();
                let mut streams = Vec::new();
                if provider_enabled(&up.config, "kisskh") {
                    if let Some(show) = kisskh::find_show(http, &title).await {
                        streams = kisskh::episode_streams(http, &chrome, &show, episode).await;
                    }
                }
                (streams, started.elapsed().as_millis() as u64)
            };
            let pearl = async {
                let started = Instant::now();
                let streams = if provider_enabled(&up.config, "kissasian") {
                    kissasian::streams(http, &chrome, &title, season, episode).await
                } else {
                    Vec::new()
                };
                (streams, started.elapsed().as_millis() as u64)
            };
            let ((zenith, zenith_took), (pearl, pearl_took)) = tokio::join!(zenith, pearl);
            found.extend(zenith);
            found.extend(pearl);
            timings.insert("kisskh".into(), json!(zenith_took));
            timings.insert("kissasian".into(), json!(pearl_took));
        }
    }
    let streams = present(&ctx, &up, &headers, found)?;
    api::ok(json!({
        "tmdbId": tmdb_id,
        "type": "drama",
        "count": streams.len(),
        "providerTimings": timings,
        "streams": streams,
    }))
}

/// Anime episodes, addressed as `show-slug/episode`.
#[debug_handler]
async fn anime(
    State(ctx): State<AppContext>,
    Path(rest): Path<String>,
    Query(params): Params,
    headers: HeaderMap,
) -> Result<Response> {
    let up = upstream(&ctx).await?;
    let chrome = Chrome::from_context(&ctx)?;
    if !chrome.enabled() || !provider_enabled(&up.config, "anikai") {
        return api::ok(json!({ "streams": [], "message": "Anime fetches disabled" }));
    }
    let mut parts = rest.trim_matches('/').splitn(2, '/');
    let slug = parts.next().unwrap_or_default();
    let episode = parts
        .next()
        .and_then(|episode| episode.parse().ok())
        .or_else(|| number(&params, "ep"))
        .or_else(|| number(&params, "episode"))
        .unwrap_or(1);
    let found = anikai::streams(&chrome, slug, episode).await;
    let streams = present(&ctx, &up, &headers, found)?;
    api::ok(json!({ "slug": slug, "episode": episode, "count": streams.len(), "streams": streams }))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/streams")
        .add("/anime/{*rest}", get(anime).post(anime))
        .add("/drama/{kind}/{tmdb_id}", get(drama))
        .add("/{kind}/{tmdb_id}/live", get(live))
        .add("/{kind}/{tmdb_id}", get(title))
}

/// A finished run of server-sent events.
fn events(body: String) -> Result<Response> {
    let mut response = api::typed(StatusCode::OK, "text/event-stream", body)?;
    response.headers_mut().insert(
        axum::http::header::CACHE_CONTROL,
        axum::http::HeaderValue::from_static("no-cache"),
    );
    Ok(response)
}
