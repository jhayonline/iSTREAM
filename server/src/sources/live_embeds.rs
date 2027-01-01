//! Live sport that plays inside third-party embeds: Streamed ("Relay"),
//! Livesport ("Stadium") and pay-per-view events ("Event"). Each finds the
//! embed over plain HTTP, then opens it in the browser to see which
//! playlist the player asks for.
//!
//! Written from the Node providers; not yet run against the live sites.

use std::time::Duration;

use regex::Regex;
use reqwest::header;
use serde_json::{json, Value};

use crate::{
    browser::{is_playlist, Chrome, Seen, Visit},
    streams::proxy::is_internal,
};

const MOBILE_USER_AGENT: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1";
const STREAMED: &str = "https://streamed.pk";
const PPV_API: &str = "https://api.ppv.to/api";
const MODISTREAMS: &str = "https://modistreams.org";
/// Embeds opened for one fixture; each costs a browser.
const EMBEDS_PER_FIXTURE: usize = 2;
const PLAYER_PARTS: &[&str] = &[
    "#player",
    "video",
    ".play-button",
    ".vjs-big-play-button",
    ".ratio-16x9",
    "canvas",
];

async fn get_json(http: &reqwest::Client, url: &str, referer: &str) -> Option<Value> {
    http.get(url)
        .header(header::USER_AGENT, MOBILE_USER_AGENT)
        .header(header::REFERER, format!("{referer}/"))
        .header(header::ORIGIN, referer)
        .timeout(Duration::from_secs(8))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .await
        .ok()
}

/// Whether an address handed over by another site is safe to open.
fn is_outside_page(url: &str) -> bool {
    reqwest::Url::parse(url)
        .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && !is_internal(&url))
}

fn rank(url: &str) -> u8 {
    if url.contains("4k") {
        4
    } else if url.contains("1080") {
        3
    } else if url.contains("720") {
        2
    } else {
        1
    }
}

/// The playlists an embed asked for, best first, as `(address, headers, quality)`.
#[must_use]
pub fn playlists(seen: &Seen, referer: &str) -> Vec<(String, Value, &'static str)> {
    let mut found: Vec<_> = seen
        .requests
        .iter()
        .filter(|request| is_playlist(&request.url))
        .collect();
    found.sort_by_key(|request| std::cmp::Reverse(rank(&request.url)));
    found
        .into_iter()
        .map(|request| {
            let quality = match rank(&request.url) {
                3 | 4 => "1080p",
                2 => "720p",
                _ => "Auto",
            };
            (
                request.url.clone(),
                Value::Object(request.replay_headers(referer)),
                quality,
            )
        })
        .collect()
}

fn is_main_playlist(url: &str) -> bool {
    is_playlist(url)
        && ["index.m3u8", "master.m3u8", "playlist.m3u8", "mono.ts.m3u8"]
            .iter()
            .any(|name| url.contains(name))
}

/// Open an embed and collect the playlists its player asks for.
async fn resolve(
    chrome: &Chrome,
    embed: &str,
    referer: &str,
    provider: &str,
) -> Vec<(String, Value, &'static str)> {
    if !is_outside_page(embed) {
        return Vec::new();
    }
    let mut visit = Visit::for_playlist(embed);
    visit.referer = Some(referer.to_string());
    visit.enough = is_main_playlist;
    visit.click = PLAYER_PARTS;
    visit.limit = Duration::from_secs(20);
    match chrome.visit(visit).await {
        Ok(seen) => playlists(&seen, referer),
        Err(error) => {
            tracing::warn!(provider, %error, "browser lookup failed");
            Vec::new()
        }
    }
}

fn live_stream(
    title: &str,
    provider: &str,
    source: &str,
    found: (String, Value, &'static str),
) -> Value {
    let (url, headers, quality) = found;
    json!({
        "title": title,
        "url": url,
        "quality": quality,
        "provider": provider,
        "source": source,
        "format": "hls",
        "isLive": true,
        "headers": headers,
    })
}

/// The fixture a viewer named: a Streamed watch address, an id, or words
/// from the title.
#[must_use]
pub fn streamed_query(name: &str) -> String {
    Regex::new(r"streamed\.pk/watch/([^/?#]+)")
        .ok()
        .and_then(|watch| watch.captures(name).map(|found| found[1].to_string()))
        .unwrap_or_else(|| name.trim_matches('/').to_string())
}

/// The fixture in Streamed's lists that best fits a query.
#[must_use]
pub fn pick_fixture<'a>(fixtures: &'a [Value], query: &str) -> Option<&'a Value> {
    let words = query.to_lowercase().replace('-', " ");
    fixtures.iter().find(|fixture| {
        let title = fixture
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_lowercase();
        let id = fixture
            .get("id")
            .and_then(Value::as_str)
            .unwrap_or_default();
        (!title.is_empty() && (title.contains(&words) || words.contains(&title)))
            || (!id.is_empty() && id.contains(query))
    })
}

async fn streamed_fixtures(http: &reqwest::Client) -> Vec<Value> {
    let list = |value: Option<Value>| {
        value
            .and_then(|value| value.as_array().cloned())
            .unwrap_or_default()
    };
    let mut fixtures = list(
        get_json(
            http,
            &format!("{STREAMED}/api/matches/live/popular"),
            STREAMED,
        )
        .await,
    );
    let sports = list(get_json(http, &format!("{STREAMED}/api/sports"), STREAMED).await);
    let lists = futures::future::join_all(
        sports
            .iter()
            .filter_map(|sport| sport.get("id")?.as_str())
            .map(|id| {
                let url = format!("{STREAMED}/api/matches/{id}");
                async move { get_json(http, &url, STREAMED).await }
            }),
    )
    .await;
    fixtures.extend(lists.into_iter().flat_map(list));
    let mut seen = std::collections::HashSet::new();
    fixtures.retain(|fixture| {
        fixture
            .get("id")
            .and_then(Value::as_str)
            .is_some_and(|id| seen.insert(id.to_string()))
    });
    fixtures
}

/// Streams for a fixture from Streamed.
pub async fn streamed(http: &reqwest::Client, chrome: &Chrome, name: &str) -> Vec<Value> {
    let query = streamed_query(name);
    if query.is_empty() {
        return Vec::new();
    }
    let fixtures = streamed_fixtures(http).await;
    let Some(fixture) = pick_fixture(&fixtures, &query) else {
        return Vec::new();
    };
    let title = fixture
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Live");

    let mut embeds: Vec<(String, String)> = Vec::new();
    for source in fixture
        .get("sources")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let (Some(kind), Some(id)) = (
            source.get("source").and_then(Value::as_str),
            source.get("id").and_then(Value::as_str),
        ) else {
            continue;
        };
        let offered = get_json(
            http,
            &format!("{STREAMED}/api/stream/{kind}/{id}"),
            STREAMED,
        )
        .await;
        for stream in offered
            .as_ref()
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(embed) = stream.get("embedUrl").and_then(Value::as_str) {
                let language = stream
                    .get("language")
                    .and_then(Value::as_str)
                    .unwrap_or("Unknown");
                let number = stream.get("streamNo").and_then(Value::as_u64).unwrap_or(1);
                embeds.push((
                    embed.to_string(),
                    format!("{title} - {language} (Stream {number})"),
                ));
            }
        }
        if embeds.len() >= EMBEDS_PER_FIXTURE {
            break;
        }
    }
    embeds.truncate(EMBEDS_PER_FIXTURE);

    let referer = format!("{STREAMED}/");
    let resolved = futures::future::join_all(
        embeds
            .iter()
            .map(|(embed, _)| resolve(chrome, embed, &referer, "Relay")),
    )
    .await;
    embeds
        .iter()
        .zip(resolved)
        .flat_map(|((_, label), found)| {
            found
                .into_iter()
                .map(move |one| live_stream(label, "Relay", "streamed", one))
        })
        .collect()
}

/// The Livesport page for a fixture named in an address.
#[must_use]
pub fn livesport_page(name: &str) -> Option<String> {
    let name = name.trim_matches('/');
    Regex::new(r"^[A-Za-z0-9][A-Za-z0-9_-]*$")
        .ok()?
        .is_match(name)
        .then(|| format!("https://livesport.su/watch/{name}/admin/1"))
}

/// Streams for a fixture from Livesport.
pub async fn livesport(chrome: &Chrome, name: &str) -> Vec<Value> {
    let Some(page) = livesport_page(name) else {
        return Vec::new();
    };
    let title = name.trim_matches('/').replace('-', " ");
    resolve(chrome, &page, "https://livesport.su/", "Stadium")
        .await
        .into_iter()
        .map(|found| live_stream(&title, "Stadium", "livesport", found))
        .collect()
}

/// Pay-per-view events are addressed as `league/2027-01-01/home-away`.
#[must_use]
pub fn is_event_address(name: &str) -> bool {
    Regex::new(r"(?i)^[a-z0-9-]+/\d{4}-\d{2}-\d{2}/[a-z0-9-]+$")
        .is_ok_and(|address| address.is_match(name.trim()))
}

/// `(address, name)` of the listed event that fits a query.
#[must_use]
pub fn pick_event(listing: &Value, query: &str) -> Option<(String, String)> {
    let search = query.to_lowercase();
    let words = search.replace('-', " ");
    listing
        .get("streams")?
        .as_array()?
        .iter()
        .flat_map(|category| {
            category
                .get("streams")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
        })
        .find_map(|event| {
            let address = event.get("uri_name")?.as_str()?;
            let name = event
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let (lower_address, lower_name) = (address.to_lowercase(), name.to_lowercase());
            let fits = lower_address.contains(&search)
                || search.contains(&lower_address)
                || (!lower_name.is_empty()
                    && (lower_name.contains(&words) || words.contains(&lower_name)));
            (fits && is_event_address(address)).then(|| (address.to_string(), name.to_string()))
        })
}

/// Streams for a pay-per-view event.
pub async fn pay_per_view(http: &reqwest::Client, chrome: &Chrome, name: &str) -> Vec<Value> {
    let name = name.trim_matches('/');
    let (address, title) = if is_event_address(name) {
        (
            name.to_lowercase(),
            name.rsplit('/').next().unwrap_or(name).replace('-', " "),
        )
    } else {
        let listing = get_json(http, &format!("{PPV_API}/streams"), "https://ppv.to").await;
        let Some(found) = listing
            .as_ref()
            .and_then(|listing| pick_event(listing, name))
        else {
            return Vec::new();
        };
        found
    };

    let referer = format!("{MODISTREAMS}/");
    let mut found = resolve(
        chrome,
        &format!("{MODISTREAMS}/embed/{address}"),
        &referer,
        "Event",
    )
    .await;
    if found.is_empty() {
        // The event's own record can name a different embed.
        let detail = get_json(
            http,
            &format!("{PPV_API}/streams/{address}"),
            "https://ppv.to",
        )
        .await;
        let embed = detail.as_ref().and_then(|detail| {
            detail
                .get("data")?
                .get("sources")?
                .as_array()?
                .iter()
                .find_map(|source| {
                    (source.get("type")?.as_str()? == "iframe")
                        .then(|| source.get("data")?.as_str().map(str::to_string))?
                })
        });
        if let Some(embed) = embed {
            found = resolve(chrome, &embed, &referer, "Event").await;
        }
    }
    found
        .into_iter()
        .take(1)
        .map(|one| live_stream(&title, "Event", "modistreams", one))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::SeenRequest;

    #[test]
    fn picks_a_fixture_by_title_or_id() {
        let fixtures = vec![
            json!({ "id": "arsenal-vs-chelsea-123", "title": "Arsenal vs Chelsea" }),
            json!({ "id": "x", "title": "" }),
        ];
        assert!(pick_fixture(&fixtures, "arsenal-vs-chelsea").is_some());
        assert!(pick_fixture(&fixtures, "chelsea-123").is_some());
        assert!(pick_fixture(&fixtures, "liverpool").is_none());
        assert_eq!(
            streamed_query("https://streamed.pk/watch/arsenal-vs-chelsea-123/admin/1"),
            "arsenal-vs-chelsea-123"
        );
    }

    #[test]
    fn orders_playlists_by_quality_and_keeps_their_headers() {
        let request = |url: &str| SeenRequest {
            url: url.into(),
            headers: serde_json::Map::new(),
        };
        let seen = Seen {
            requests: vec![
                request("https://a.example/index.m3u8"),
                request("https://a.example/1080/index.m3u8"),
                request("https://a.example/logo.png"),
            ],
            ..Seen::default()
        };
        let found = playlists(&seen, "https://streamed.pk/");
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].2, "1080p");
        assert_eq!(found[0].1["Referer"], "https://streamed.pk/");
    }

    #[test]
    fn only_opens_pages_out_on_the_internet() {
        assert!(is_outside_page("https://embedsports.top/embed/admin/x/1"));
        assert!(!is_outside_page("http://127.0.0.1:5150/config"));
        assert!(!is_outside_page("file:///etc/passwd"));
        assert!(!is_outside_page("javascript:alert(1)"));
    }

    #[test]
    fn recognises_and_finds_pay_per_view_events() {
        assert!(is_event_address("ufc/2027-01-01/jones-vs-aspinall"));
        assert!(!is_event_address("jones-vs-aspinall"));
        assert_eq!(
            livesport_page("a-vs-b-1"),
            Some("https://livesport.su/watch/a-vs-b-1/admin/1".into())
        );
        assert_eq!(livesport_page("a/../b"), None);
        let listing = json!({ "streams": [{ "streams": [
            { "uri_name": "ufc/2027-01-01/jones-vs-aspinall", "name": "Jones vs Aspinall" },
            { "uri_name": "../../elsewhere", "name": "Odd" }] }] });
        assert_eq!(
            pick_event(&listing, "jones-vs-aspinall").map(|(address, _)| address),
            Some("ufc/2027-01-01/jones-vs-aspinall".into())
        );
        assert_eq!(pick_event(&listing, "odd"), None);
    }
}
