//! The stream proxy: fetches playlists, media and subtitles from hosts that
//! demand headers a browser cannot send, and serves them to the player.

use std::collections::HashMap;

use axum::{
    body::Body,
    http::{header, HeaderMap, HeaderValue, StatusCode},
};
use loco_rs::prelude::*;
use reqwest::Url;
use serde_json::{Map, Value};

use crate::{
    streams::proxy::{self, Fetcher},
    views::api,
};

type Params = Query<HashMap<String, String>>;

/// A JSON error with permissive CORS, like every other proxy answer.
fn refuse(status: StatusCode, message: &str) -> Result<Response> {
    format::render()
        .status(status)
        .header("Access-Control-Allow-Origin", "*")
        .json(proxy::error_body(message))
}

/// Players on any origin may read the answer; `cacheable` ones may keep it.
fn open_to_all(mut response: Response, cacheable: bool) -> Result<Response> {
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        HeaderValue::from_static("*"),
    );
    if cacheable {
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=3600"),
        );
    }
    Ok(response)
}

struct Target {
    url: Url,
    headers: Map<String, Value>,
}

/// The upstream address a request is allowed to fetch, from its token.
fn target(
    ctx: &AppContext,
    params: &HashMap<String, String>,
) -> std::result::Result<Target, (StatusCode, &'static str)> {
    let token = params
        .get("h_token")
        .ok_or((StatusCode::FORBIDDEN, "Signed proxy token required"))?;
    let (url, headers) =
        proxy::open(ctx, token).ok_or((StatusCode::FORBIDDEN, "Invalid or expired token"))?;
    let url = if url.starts_with("//") {
        format!("https:{url}")
    } else {
        url
    };
    let url = Url::parse(&url).map_err(|_| (StatusCode::BAD_REQUEST, "Invalid target URL"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err((StatusCode::BAD_REQUEST, "Invalid target URL"));
    }
    if proxy::is_internal(&url) {
        return Err((StatusCode::FORBIDDEN, "Target is an internal address"));
    }
    Ok(Target { url, headers })
}

async fn fetch(
    fetcher: &Fetcher,
    target: &Target,
    range: Option<&HeaderValue>,
) -> std::result::Result<reqwest::Response, reqwest::Error> {
    let mut request = fetcher.0.get(target.url.clone());
    for (name, value) in proxy::upstream_headers(&target.headers) {
        request = request.header(name, value);
    }
    if let Some(range) = range {
        request = request.header(header::RANGE, range);
    }
    request.send().await
}

fn upstream_header(response: &reqwest::Response, name: header::HeaderName) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_string)
}

/// A response that streams the upstream body through.
fn pass_through(
    upstream: reqwest::Response,
    content_type: &str,
    download_as: Option<&str>,
) -> Result<Response> {
    let status = StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::OK);
    let mut response = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
        .header(header::CACHE_CONTROL, "public, max-age=3600")
        .header(
            header::ACCEPT_RANGES,
            upstream_header(&upstream, header::ACCEPT_RANGES)
                .unwrap_or_else(|| "bytes".to_string()),
        );
    for name in [header::CONTENT_LENGTH, header::CONTENT_RANGE] {
        if let Some(value) = upstream_header(&upstream, name.clone()) {
            response = response.header(name, value);
        }
    }
    if let Some(filename) = download_as {
        let safe: String = filename
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || " ._-()".contains(*c))
            .collect();
        let safe = if safe.trim().is_empty() {
            "video.mp4".to_string()
        } else {
            safe
        };
        response = response.header(
            header::CONTENT_DISPOSITION,
            format!("attachment; filename=\"{safe}\""),
        );
    }
    response
        .body(Body::from_stream(upstream.bytes_stream()))
        .map_err(|error| Error::string(&error.to_string()))
}

/// A playlist, rewritten so everything it lists comes back through the proxy.
#[debug_handler]
async fn playlist(
    State(ctx): State<AppContext>,
    Query(params): Params,
    headers: HeaderMap,
) -> Result<Response> {
    let target = match target(&ctx, &params) {
        Ok(target) => target,
        Err((status, message)) => return refuse(status, message),
    };
    let fetcher = Fetcher::from_context(&ctx)?;
    let upstream = match fetch(&fetcher, &target, headers.get(header::RANGE)).await {
        Ok(upstream) => upstream,
        Err(error) => return refuse(StatusCode::BAD_GATEWAY, &error.without_url().to_string()),
    };
    if !upstream.status().is_success() {
        let status =
            StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        return refuse(status, &format!("M3U8 fetch failed: {}", status.as_u16()));
    }

    let address = target.url.as_str().to_string();
    let kind = upstream_header(&upstream, header::CONTENT_TYPE).unwrap_or_default();
    if proxy::looks_like_segment(&address) {
        return pass_through(upstream, &proxy::content_type(Some(&kind), &address), None);
    }

    // Relative URIs resolve against where the playlist ended up after redirects.
    let base = upstream.url().clone();
    let status = StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::OK);
    let mut body = match upstream.text().await {
        Ok(body) => body,
        Err(error) => return refuse(StatusCode::BAD_GATEWAY, &error.without_url().to_string()),
    };
    let is_playlist = kind.to_lowercase().contains("mpegurl")
        || address.contains(".m3u8")
        || body.trim_start().starts_with("#EXTM3U");
    if !is_playlist {
        let kind = if kind.is_empty() {
            "text/plain".to_string()
        } else {
            kind
        };
        return open_to_all(api::typed(status, &kind, body)?, false);
    }

    if params.get("adsurgery").is_some_and(|flag| flag == "1") {
        let (cleaned, removed) = proxy::strip_ads(&body);
        if removed > 0 {
            tracing::info!(removed, "cut ad segments from a playlist");
        }
        body = cleaned;
    }
    let config = crate::models::settings::Model::merged(&ctx).await?;
    let server = proxy::server_url(&config, &headers);
    let rewritten = proxy::rewrite_playlist(&ctx, &body, &base, &server, &target.headers)?;
    open_to_all(
        api::typed(StatusCode::OK, "application/vnd.apple.mpegurl", rewritten)?,
        false,
    )
}

/// A media file or segment, streamed through with byte ranges intact.
#[debug_handler]
async fn media(
    State(ctx): State<AppContext>,
    Query(params): Params,
    headers: HeaderMap,
) -> Result<Response> {
    let target = match target(&ctx, &params) {
        Ok(target) => target,
        Err((status, message)) => return refuse(status, message),
    };
    let fetcher = Fetcher::from_context(&ctx)?;
    let download = params.get("download").is_some_and(|flag| flag == "1");
    let whole = download || params.get("force200").is_some_and(|flag| flag == "1");
    let range = if whole {
        None
    } else {
        headers.get(header::RANGE)
    };

    let mut upstream = fetch(&fetcher, &target, range).await;
    // Some hosts refuse ranged requests outright but serve the whole file.
    if range.is_some()
        && upstream
            .as_ref()
            .is_ok_and(|response| !response.status().is_success())
    {
        upstream = fetch(&fetcher, &target, None).await;
    }
    let upstream = match upstream {
        Ok(upstream) => upstream,
        Err(error) => return refuse(StatusCode::BAD_GATEWAY, &error.without_url().to_string()),
    };
    if !upstream.status().is_success() {
        let status =
            StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        return refuse(status, &format!("TS fetch failed: {}", status.as_u16()));
    }

    let forced = params.get("forceType").filter(|kind| {
        kind.split_once('/').is_some_and(|(family, name)| {
            let plain = |part: &str| {
                !part.is_empty()
                    && part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || ".+-".contains(c))
            };
            plain(family) && plain(name)
        })
    });
    let kind = match forced {
        Some(kind) => kind.clone(),
        None => proxy::content_type(
            upstream_header(&upstream, header::CONTENT_TYPE).as_deref(),
            target.url.as_str(),
        ),
    };
    let filename = download.then(|| params.get("filename").map_or("video.mp4", String::as_str));
    pass_through(upstream, &kind, filename)
}

/// A subtitle file, converted to WebVTT when it is SubRip.
#[debug_handler]
async fn subtitle(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let target = match target(&ctx, &params) {
        Ok(target) => target,
        Err((status, message)) => return refuse(status, message),
    };
    let fetcher = Fetcher::from_context(&ctx)?;
    let upstream = match fetch(&fetcher, &target, None).await {
        Ok(upstream) => upstream,
        Err(error) => return refuse(StatusCode::BAD_GATEWAY, &error.without_url().to_string()),
    };
    if !upstream.status().is_success() {
        let status =
            StatusCode::from_u16(upstream.status().as_u16()).unwrap_or(StatusCode::BAD_GATEWAY);
        return refuse(
            status,
            &format!("subtitle fetch failed: {}", status.as_u16()),
        );
    }
    let kind = upstream_header(&upstream, header::CONTENT_TYPE).unwrap_or_default();
    let body = match upstream.text().await {
        Ok(body) => body,
        Err(error) => return refuse(StatusCode::BAD_GATEWAY, &error.without_url().to_string()),
    };
    let subrip =
        proxy::has_extension(target.url.as_str(), &["srt"]) || body.trim_start().starts_with('1');
    let (kind, body) = if subrip {
        ("text/vtt".to_string(), proxy::srt_to_vtt(&body))
    } else if kind.is_empty() {
        ("text/vtt".to_string(), body)
    } else {
        (kind, body)
    };
    open_to_all(api::typed(StatusCode::OK, &kind, body)?, true)
}

pub fn routes() -> Routes {
    Routes::new()
        .add("/m3u8-proxy", get(playlist))
        .add("/ts-proxy", get(media))
        .add("/sub-proxy", get(subtitle))
}
