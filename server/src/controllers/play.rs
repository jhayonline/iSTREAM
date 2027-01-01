//! One stream for a title, ready to play: the best the providers offer that
//! actually answers.

use std::time::Duration;

use axum::{
    http::{HeaderMap, StatusCode},
    response::Redirect,
};
use loco_rs::prelude::*;
use regex::Regex;
use serde_json::{json, Value};

use super::{
    hitv,
    moviebox::{number, upstream, Params, Upstream},
    streams::{gather, present, Wanted},
};
use crate::{
    sources::tmdb,
    streams::proxy::{self, Fetcher},
    views::api,
};

/// How long a stream gets to answer before the next one is tried.
const CHECK_TIMEOUT: Duration = Duration::from_secs(2);
/// How many streams are checked before settling for the best-looking one.
const CHECKED: usize = 5;

/// Catalogue ids are long numbers; TMDB ids are short.
fn is_catalogue_id(id: &str) -> bool {
    id.len() >= 15 && id.chars().all(|c| c.is_ascii_digit())
}

/// The TMDB id of a catalogue title, found through its name.
async fn tmdb_id_of(up: &Upstream, catalogue_id: &str, kind: &str) -> Option<String> {
    let api_key = up
        .config
        .get("tmdbApiKeys")
        .and_then(|keys| keys[0].as_str())?;
    let show = hitv::detail(up, catalogue_id).await?;
    let mut title = show["title"].as_str()?.to_string();
    for pattern in [r"(?i)\s*S\d+(-S\d+)?", r"(?i)\s*Season\s*\d+"] {
        if let Ok(re) = Regex::new(pattern) {
            title = re.replace_all(&title, "").into_owned();
        }
    }
    let title = title.split(" (Ep").next()?.split(" - ").next()?.trim();
    let found = tmdb::search(up.client.http(), api_key, kind, title)
        .await
        .ok()?;
    Some(found.first()?["id"].as_u64()?.to_string())
}

/// Whether the stream's address answers a request made the way a player
/// would make it.
async fn answers(fetcher: &Fetcher, stream: &Value) -> bool {
    let Some(url) = stream["url"]
        .as_str()
        .and_then(|url| reqwest::Url::parse(url).ok())
    else {
        return false;
    };
    if proxy::is_internal(&url) {
        return false;
    }
    let carried = stream["headers"].as_object().cloned().unwrap_or_default();
    let mut request = fetcher.0.head(url).timeout(CHECK_TIMEOUT);
    for (name, value) in proxy::upstream_headers(&carried) {
        request = request.header(name, value);
    }
    request
        .send()
        .await
        .is_ok_and(|response| response.status().is_success())
}

fn height(stream: &Value) -> u32 {
    let digits: String = stream["quality"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    digits.parse().unwrap_or(0)
}

#[debug_handler]
async fn best(
    State(ctx): State<AppContext>,
    Path((kind, id)): Path<(String, String)>,
    Query(params): Params,
    headers: HeaderMap,
) -> Result<Response> {
    if !matches!(kind.as_str(), "movie" | "series" | "tv") {
        return api::fail(StatusCode::BAD_REQUEST, "INVALID_TYPE");
    }
    let up = upstream(&ctx).await?;
    let mut wanted = Wanted {
        kind,
        tmdb_id: id,
        season: number(&params, "season").unwrap_or(1),
        episode: number(&params, "episode").unwrap_or(1),
    };
    if is_catalogue_id(&wanted.tmdb_id) {
        if let Some(tmdb_id) = tmdb_id_of(&up, &wanted.tmdb_id, wanted.tmdb_kind()).await {
            wanted.tmdb_id = tmdb_id;
        }
    }

    let mut streams = gather(&ctx, &up, &wanted, false).await?.streams;
    streams.sort_by_key(|stream| std::cmp::Reverse(height(stream)));
    let fetcher = Fetcher::from_context(&ctx)?;
    let mut chosen = None;
    for (index, stream) in streams.iter().enumerate().take(CHECKED) {
        if answers(&fetcher, stream).await {
            chosen = Some(index);
            break;
        }
    }
    // `present` filters by the admin's quality rules and wraps in the proxy.
    let candidates = match chosen {
        Some(index) => vec![streams.swap_remove(index)],
        None => streams,
    };
    let Some(stream) = present(&ctx, &up, &headers, candidates)?.into_iter().next() else {
        return api::fail(StatusCode::NOT_FOUND, "No streams found");
    };

    if params.get("redirect").is_some_and(|flag| flag == "1") {
        if let Some(url) = stream["url"].as_str() {
            return Ok(Redirect::temporary(url).into_response());
        }
    }
    api::ok(json!({
        "tmdbId": wanted.tmdb_id,
        "realTmdbId": wanted.tmdb_id,
        "title": stream["title"],
        "url": stream["url"],
        "quality": stream["quality"],
        "subtitles": stream["subtitles"].as_array().cloned().unwrap_or_default(),
        "headers": stream["headers"],
    }))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/play")
        .add("/{kind}/{id}", get(best))
}
