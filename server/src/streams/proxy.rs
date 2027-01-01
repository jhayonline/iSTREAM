//! The stream proxy's moving parts: signed tokens that name an upstream URL,
//! wrapping provider streams in proxy URLs, and rewriting HLS playlists so
//! every playlist, key and segment they point at comes back through us.
//!
//! The proxy only fetches URLs this server signed, so it cannot be used to
//! reach arbitrary addresses.

use std::{net::IpAddr, time::Duration};

use axum::http::HeaderMap;
use loco_rs::{auth::jwt::JWT, prelude::*};
use regex::Regex;
use reqwest::Url;
use serde_json::{json, Map, Value};

/// How long a proxy URL keeps working.
const TOKEN_TTL_SECONDS: u64 = 4 * 60 * 60;
const TOKEN_SUBJECT: &str = "stream-proxy";
pub const DEFAULT_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

/// Request headers that describe our own connection, never the upstream's.
const HOP_HEADERS: [&str; 8] = [
    "host",
    "connection",
    "content-length",
    "content-type",
    "accept-encoding",
    "if-none-match",
    "if-modified-since",
    "range",
];
const AD_KEYWORDS: [&str; 12] = [
    "googleads",
    "googlesyndication",
    "doubleclick",
    "adsystem",
    "adserver",
    "google-analytics",
    "googletagmanager",
    "ads",
    "pre-roll",
    "mid-roll",
    "post-roll",
    "cdn.ads",
];
/// Segments shorter than this, in seconds, are treated as ad stingers.
const SUSPICIOUS_DURATION: f64 = 2.0;

/// The HTTP client the proxy fetches upstream media with.
#[derive(Clone)]
pub struct Fetcher(pub reqwest::Client);

impl Fetcher {
    /// # Errors
    /// When the HTTP client cannot be built.
    pub fn new() -> std::result::Result<Self, reqwest::Error> {
        let redirects = reqwest::redirect::Policy::custom(|attempt| {
            if is_internal(attempt.url()) {
                attempt.error("redirect to an internal address")
            } else if attempt.previous().len() > 5 {
                attempt.error("too many redirects")
            } else {
                attempt.follow()
            }
        });
        // No overall timeout: a film is one long response.
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(30))
            .redirect(redirects)
            .build()?;
        Ok(Self(client))
    }

    /// The instance registered at boot.
    ///
    /// # Errors
    /// When the app booted without registering it.
    pub fn from_context(ctx: &AppContext) -> Result<Self> {
        ctx.shared_store
            .get::<Self>()
            .ok_or_else(|| Error::string("stream fetcher is not registered"))
    }
}

/// Whether a URL points at this machine or a private network.
#[must_use]
pub fn is_internal(url: &Url) -> bool {
    let Some(host) = url.host_str() else {
        return true;
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if host.eq_ignore_ascii_case("localhost")
        || host.ends_with(".localhost")
        || host.ends_with(".local")
    {
        return true;
    }
    match host.parse::<IpAddr>() {
        Ok(IpAddr::V4(ip)) => {
            ip.is_loopback()
                || ip.is_private()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
        }
        Ok(IpAddr::V6(ip)) => {
            ip.is_loopback()
                || ip.is_unspecified()
                || (ip.segments()[0] & 0xfe00) == 0xfc00
                || (ip.segments()[0] & 0xffc0) == 0xfe80
        }
        Err(_) => false,
    }
}

fn signer(ctx: &AppContext) -> Result<JWT> {
    Ok(JWT::new(&ctx.config.get_jwt_config()?.secret))
}

/// A token that lets the proxy fetch `url` with `headers` for a few hours.
///
/// # Errors
/// When signing fails.
pub fn seal(ctx: &AppContext, url: &str, headers: &Map<String, Value>) -> Result<String> {
    let mut claims = Map::new();
    claims.insert("u".into(), url.into());
    claims.insert("h".into(), headers.clone().into());
    signer(ctx)?
        .generate_token(TOKEN_TTL_SECONDS, TOKEN_SUBJECT.to_string(), claims)
        .map_err(|error| Error::string(&error.to_string()))
}

/// The URL and headers a token was made for; `None` when it is forged,
/// damaged or expired.
#[must_use]
pub fn open(ctx: &AppContext, token: &str) -> Option<(String, Map<String, Value>)> {
    let data = signer(ctx).ok()?.validate(token).ok()?;
    if data.claims.pid != TOKEN_SUBJECT {
        return None;
    }
    let url = data.claims.claims.get("u")?.as_str()?.to_string();
    let headers = data
        .claims
        .claims
        .get("h")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    Some((url, headers))
}

/// Whether streams should be handed out as proxy URLs.
#[must_use]
pub fn enabled(config: &Map<String, Value>) -> bool {
    config
        .get("enableProxy")
        .and_then(Value::as_bool)
        .unwrap_or(true)
}

/// The address clients reach this server at: the configured one, or what the
/// request says.
#[must_use]
pub fn server_url(config: &Map<String, Value>, headers: &HeaderMap) -> String {
    if let Some(configured) = config
        .get("serverUrl")
        .and_then(Value::as_str)
        .filter(|url| !url.is_empty())
    {
        return configured.trim_end_matches('/').to_string();
    }
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .filter(|v| !v.is_empty())
    };
    let host = header("x-forwarded-host")
        .or_else(|| header("host"))
        .unwrap_or("localhost");
    let forwarded = header("x-forwarded-proto")
        .and_then(|value| value.split(',').next())
        .map(str::trim);
    let bare = host.rsplit_once(':').map_or(host, |(name, port)| {
        if port.chars().all(|c| c.is_ascii_digit()) {
            name
        } else {
            host
        }
    });
    let local = matches!(bare, "localhost" | "127.0.0.1" | "[::1]" | "::1");
    let scheme = if local {
        "http"
    } else {
        forwarded.unwrap_or("http")
    };
    format!("{scheme}://{host}")
}

/// Replace each stream's URL, and its subtitles', with proxy URLs.
///
/// # Errors
/// When signing fails.
pub fn wrap(ctx: &AppContext, streams: Vec<Value>, server: &str) -> Result<Vec<Value>> {
    let own_host = Url::parse(server)
        .ok()
        .and_then(|url| url.host_str().map(str::to_string));
    streams
        .into_iter()
        .map(|mut stream| {
            let Some(url) = stream["url"].as_str().map(str::to_string) else {
                return Ok(stream);
            };
            if stream["skipProxy"] == true {
                return Ok(stream);
            }
            let parsed = Url::parse(&url).ok();
            let already = parsed.as_ref().is_some_and(|parsed| {
                let proxied =
                    parsed.path().contains("/m3u8-proxy") || parsed.path().contains("/ts-proxy");
                proxied && parsed.host_str().map(str::to_string) == own_host
            });
            if already {
                return Ok(stream);
            }
            let headers = stream["headers"].as_object().cloned().unwrap_or_default();
            let token = seal(ctx, &url, &headers)?;
            let playlist = stream["format"] == "hls" || has_extension(&url, &["m3u8"]);
            let file = has_extension(&url, &["mp4", "mkv"]);
            let route = if playlist || !file {
                "m3u8-proxy"
            } else {
                "ts-proxy"
            };
            stream["url"] = format!("{server}/{route}?h_token={token}").into();

            if let Some(subtitles) = stream["subtitles"].as_array_mut() {
                for subtitle in subtitles {
                    if let Some(source) = subtitle["url"].as_str() {
                        let token = seal(ctx, source, &headers)?;
                        subtitle["url"] = format!("{server}/sub-proxy?h_token={token}").into();
                    }
                }
            }
            Ok(stream)
        })
        .collect()
}

/// Whether the URL's path ends in one of these extensions.
#[must_use]
pub fn has_extension(url: &str, extensions: &[&str]) -> bool {
    let path = url
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    extensions
        .iter()
        .any(|extension| path.ends_with(&format!(".{extension}")))
}

/// The headers to send upstream: the ones the token carries, minus those
/// that describe a connection, plus a browser's defaults.
#[must_use]
pub fn upstream_headers(carried: &Map<String, Value>) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = carried
        .iter()
        .filter(|(name, _)| !HOP_HEADERS.contains(&name.to_lowercase().as_str()))
        .filter_map(|(name, value)| Some((name.clone(), value.as_str()?.to_string())))
        .collect();
    let has = |headers: &[(String, String)], wanted: &str| {
        headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case(wanted))
    };
    if !has(&headers, "user-agent") {
        headers.push(("User-Agent".into(), DEFAULT_USER_AGENT.into()));
    }
    if !has(&headers, "accept") {
        headers.push(("Accept".into(), "*/*".into()));
    }
    if !has(&headers, "origin") {
        let referer = headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("referer"))
            .map(|(_, v)| v.clone());
        if let Some(origin) = referer.and_then(|referer| Url::parse(&referer).ok()) {
            headers.push(("Origin".into(), origin.origin().ascii_serialization()));
        }
    }
    headers
}

/// The content type to answer with: upstream's, unless it is a generic or
/// disguised one, in which case the URL decides.
#[must_use]
pub fn content_type(upstream: Option<&str>, url: &str) -> String {
    let generic = upstream.is_none_or(|kind| {
        let kind = kind.to_lowercase();
        kind.contains("application/octet-stream")
            || kind.contains("zip")
            || kind.starts_with("image/")
    });
    if let (false, Some(kind)) = (generic, upstream) {
        return kind.to_string();
    }
    let kind = if has_extension(url, &["mkv"]) {
        "video/x-matroska"
    } else if has_extension(url, &["mp4"]) {
        "video/mp4"
    } else if has_extension(url, &["m3u8"]) {
        "application/vnd.apple.mpegurl"
    } else if has_extension(url, &["ts", "png", "jpg", "jpeg", "bmp"]) {
        "video/mp2t"
    } else {
        "application/octet-stream"
    };
    kind.to_string()
}

fn is_ad_url(url: &str) -> bool {
    let url = url.to_lowercase();
    AD_KEYWORDS.iter().any(|keyword| url.contains(keyword))
}

fn segment_duration(line: &str) -> f64 {
    line.strip_prefix("#EXTINF:")
        .and_then(|rest| rest.split(',').next())
        .and_then(|seconds| seconds.trim().parse().ok())
        .unwrap_or(0.0)
}

fn is_ad_segment(info: &str, url: &str) -> bool {
    let duration = segment_duration(info);
    (duration > 0.0 && duration < SUSPICIOUS_DURATION) || is_ad_url(url)
}

/// Remove ad segments from a media playlist. Returns the playlist and how
/// many segments were cut.
#[must_use]
pub fn strip_ads(playlist: &str) -> (String, usize) {
    let lines: Vec<&str> = playlist.lines().collect();
    let mut output: Vec<String> = Vec::with_capacity(lines.len());
    let (mut removed, mut longest, mut target_index) = (0, 0.0_f64, None);
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        let next = lines.get(index + 1).copied().unwrap_or_default();
        if line.trim() == "#EXT-X-DISCONTINUITY" {
            if lines
                .get(index + 2)
                .is_some_and(|url| is_ad_segment(next, url))
            {
                index += 3;
                removed += 1;
                continue;
            }
        } else if line.starts_with("#EXTINF:") {
            if is_ad_segment(line, next) {
                index += 2;
                removed += 1;
                continue;
            }
            longest = longest.max(segment_duration(line));
            output.push(line.to_string());
            if !next.is_empty() && !next.starts_with('#') {
                output.push(next.to_string());
                index += 1;
            }
            index += 1;
            continue;
        } else if line.starts_with("#EXT-X-TARGETDURATION:") {
            target_index = Some(output.len());
        } else if !line.starts_with('#') && !line.trim().is_empty() && is_ad_url(line) {
            index += 1;
            removed += 1;
            continue;
        }
        output.push(line.to_string());
        index += 1;
    }
    if let (Some(at), true) = (target_index, longest > 0.0) {
        output[at] = format!("#EXT-X-TARGETDURATION:{}", longest.ceil());
    }
    (output.join("\n"), removed)
}

/// Point every URI in a playlist back at the proxy. `base` is the playlist's
/// own address, `server` is ours.
///
/// # Errors
/// When signing fails.
pub fn rewrite_playlist(
    ctx: &AppContext,
    playlist: &str,
    base: &Url,
    server: &str,
    headers: &Map<String, Value>,
) -> Result<String> {
    let proxied = |route: &str, target: &Url, extra: &str| -> Result<String> {
        Ok(format!(
            "{server}/{route}?h_token={}{extra}",
            seal(ctx, target.as_str(), headers)?
        ))
    };
    let mut out: Vec<String> = Vec::new();
    for line in playlist.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            out.push(line.to_string());
        } else if trimmed.starts_with('#') {
            // Keys and init sections are fetched like segments; alternate
            // renditions are playlists.
            let route = if trimmed.starts_with("#EXT-X-KEY:") || trimmed.starts_with("#EXT-X-MAP:")
            {
                Some("ts-proxy")
            } else if trimmed.starts_with("#EXT-X-MEDIA:")
                || trimmed.starts_with("#EXT-X-I-FRAME-STREAM-INF:")
            {
                Some("m3u8-proxy")
            } else {
                None
            };
            let uri = route
                .and_then(|_| trimmed.split_once("URI=\""))
                .and_then(|(_, rest)| rest.split_once('"'));
            match (
                route,
                uri.and_then(|(uri, _)| base.join(uri).ok().map(|target| (uri, target))),
            ) {
                (Some(route), Some((uri, target))) => {
                    out.push(line.replacen(uri, &proxied(route, &target, "")?, 1));
                }
                _ => out.push(line.to_string()),
            }
        } else {
            let Ok(mut target) = base.join(trimmed) else {
                out.push(line.to_string());
                continue;
            };
            // Signed playlists pass their query on to the segments they list.
            if base.query().is_some() {
                let missing: Vec<(String, String)> = base
                    .query_pairs()
                    .filter(|(key, _)| !target.query_pairs().any(|(known, _)| known == *key))
                    .map(|(key, value)| (key.into_owned(), value.into_owned()))
                    .collect();
                if !missing.is_empty() {
                    target.query_pairs_mut().extend_pairs(missing);
                }
            }
            let address = target.as_str();
            if has_extension(address, &["mp3"]) {
                // Some hosts disguise transport-stream segments as audio files.
                out.push(proxied("ts-proxy", &target, "&forceType=video%2Fmp2t")?);
            } else if has_extension(address, &["ts", "mp4", "png", "jpg", "jpeg", "bmp"]) {
                out.push(proxied("ts-proxy", &target, "")?);
            } else {
                out.push(proxied("m3u8-proxy", &target, "")?);
            }
        }
    }
    Ok(out.join("\n"))
}

/// Whether a URL the playlist proxy was asked for is really a media segment.
#[must_use]
pub fn looks_like_segment(url: &str) -> bool {
    let lower = url.to_lowercase();
    let query = lower.split_once('?').map_or("", |(_, query)| query);
    has_extension(
        url,
        &[
            "ts", "m4s", "aac", "mp4", "mp3", "mkv", "png", "jpg", "jpeg", "bmp",
        ],
    ) || query == "t.m3u8"
        || query.starts_with("t.m3u8=")
}

/// SubRip subtitles as WebVTT, which is what browsers play.
#[must_use]
pub fn srt_to_vtt(srt: &str) -> String {
    let normalised = srt.replace("\r\n", "\n");
    let timestamps = Regex::new(r"(\d+:\d+:\d+),(\d+)")
        .map(|re| re.replace_all(&normalised, "$1.$2").into_owned());
    let body = timestamps.unwrap_or(normalised);
    let cues: Vec<&str> = body
        .lines()
        .filter(|line| !(line.chars().all(|c| c.is_ascii_digit()) && !line.is_empty()))
        .collect();
    format!("WEBVTT\n\n{}", cues.join("\n"))
}

/// The error body the players expect from the proxy.
#[must_use]
pub fn error_body(message: &str) -> Value {
    json!({ "error": message })
}
