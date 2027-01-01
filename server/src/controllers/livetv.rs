//! The LiveTV schedule: sports, fixtures, and the broadcasts of a fixture.

use axum::http::{HeaderMap, StatusCode};
use loco_rs::prelude::*;
use serde_json::{json, Value};

use futures::future::join_all;

use super::{
    moviebox::{text, upstream, Params, Upstream},
    sports::{lookup, Via},
};
use crate::{
    sources::livetv,
    streams::proxy::{self, Fetcher},
    views::api,
};

#[debug_handler]
async fn overview(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let up = upstream(&ctx).await?;
    let http = up.client.http();
    let sport = text(&params, "sportId");
    let (sports, matches) = futures::join!(
        livetv::sports(http),
        livetv::matches(http, sport.as_deref())
    );
    match (sports, matches) {
        (Ok(sports), Ok(matches)) => format::json(json!({ "sports": sports, "matches": matches })),
        (Err(error), _) | (_, Err(error)) => api::upstream(error),
    }
}

#[debug_handler]
async fn sports(State(ctx): State<AppContext>) -> Result<Response> {
    let up = upstream(&ctx).await?;
    match livetv::sports(up.client.http()).await {
        Ok(sports) => format::json(json!({ "sports": sports })),
        Err(error) => api::upstream(error),
    }
}

#[debug_handler]
async fn matches(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let up = upstream(&ctx).await?;
    match livetv::matches(up.client.http(), text(&params, "sportId").as_deref()).await {
        Ok(matches) => format::json(json!({ "matches": matches })),
        Err(error) => api::upstream(error),
    }
}

/// A broadcast as the streams behind it, each with a `proxyUrl` the player
/// can open; or the broadcast itself with the reason it could not be opened.
async fn opened(
    ctx: &AppContext,
    up: &Upstream,
    outside: &Fetcher,
    server: &str,
    variant: &Value,
) -> Result<Vec<Value>> {
    let player = variant["url"].as_str().unwrap_or_default();
    let playlists = match livetv::resolve(up.client.http(), &outside.0, player).await {
        Ok(playlists) => playlists,
        Err(error) => {
            let mut failed = variant.clone();
            failed["error"] = error.to_string().into();
            return Ok(vec![failed]);
        }
    };
    let mut streams = Vec::new();
    for playlist in playlists {
        let mut stream = variant.clone();
        stream["title"] =
            format!("{} (Auto)", variant["title"].as_str().unwrap_or("Stream")).into();
        stream["proxyUrl"] = if proxy::enabled(&up.config) {
            let wrapped = proxy::wrap(
                ctx,
                vec![json!({ "url": playlist, "format": "hls" })],
                server,
            )?;
            wrapped[0]["url"].clone()
        } else {
            playlist.as_str().into()
        };
        stream["url"] = playlist.into();
        streams.push(stream);
    }
    Ok(streams)
}

/// The broadcasts of one fixture. With `resolve=true` each is opened and
/// replaced by its playable streams; `stream=true` sends the same as events.
#[debug_handler]
async fn fixture(
    State(ctx): State<AppContext>,
    Query(params): Params,
    headers: HeaderMap,
) -> Result<Response> {
    let Some(url) = text(&params, "url") else {
        return api::fail(StatusCode::BAD_REQUEST, "Missing url parameter");
    };
    if !livetv::is_own_page(&url) {
        return api::fail(
            StatusCode::BAD_REQUEST,
            "url must be a LiveTV fixture address",
        );
    }
    let up = upstream(&ctx).await?;
    let mut streams = match livetv::variants(up.client.http(), &url).await {
        Ok(variants) => variants,
        Err(error) => return api::upstream(error),
    };
    let flag = |name: &str| params.get(name).is_some_and(|value| value == "true");
    if flag("resolve") || flag("stream") {
        let outside = Fetcher::from_context(&ctx)?;
        let server = proxy::server_url(&up.config, &headers);
        let broadcasts = streams
            .iter()
            .map(|variant| opened(&ctx, &up, &outside, &server, variant));
        let results = join_all(broadcasts).await;
        streams = results
            .into_iter()
            .collect::<Result<Vec<_>>>()?
            .into_iter()
            .flatten()
            .collect();
    }
    if flag("stream") {
        let sent: String = streams
            .iter()
            .map(|stream| format!("data: {stream}\n\n"))
            .collect();
        return events(sent);
    }
    format::json(json!({ "streams": streams }))
}

/// Anything else under this prefix is a fixture name to find streams for.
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
        .prefix("/api/livetv")
        .add("/", get(overview))
        .add("/sports", get(sports))
        .add("/matches", get(matches))
        .add("/match", get(fixture))
        .add("/{*name}", get(by_name))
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
