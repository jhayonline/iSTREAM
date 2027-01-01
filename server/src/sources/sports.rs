//! Football and basketball fixtures with their live streams, from the
//! sports front end of the service MovieBox runs on.

use std::time::Duration;

use serde_json::{json, Value};

use super::{SourceError, SourceResult};

const API: &str = "https://h5-api.aoneroom.com/wefeed-h5api-bff";
const SITE: &str = "https://thesports.today";
const USER_AGENT: &str = "Mozilla/5.0 (Linux; Android 6.0; Nexus 5 Build/MRA58N) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/147.0.0.0 Mobile Safari/537.36";
const DAY_MS: u128 = 24 * 3600 * 1000;

/// Match ids are long numbers; anything shorter is a name to search for.
#[must_use]
pub fn is_match_id(text: &str) -> bool {
    text.len() >= 15 && text.chars().all(|c| c.is_ascii_digit())
}

async fn call(http: &reqwest::Client, path: &str, query: &[(&str, String)]) -> SourceResult<Value> {
    let mut body: Value = http
        .get(format!("{API}{path}"))
        .query(query)
        .header("Accept", "application/json")
        .header("User-Agent", USER_AGENT)
        .header("Origin", SITE)
        .header("Referer", format!("{SITE}/"))
        .header(
            "x-client-info",
            r#"{"timezone":"Africa/Accra","system_language":"en"}"#,
        )
        .header("x-device-info", "{}")
        .timeout(Duration::from_secs(15))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    if body["code"] == 0 {
        Ok(body["data"].take())
    } else {
        Err(SourceError(format!(
            "Sports: {}",
            body["message"].as_str().unwrap_or("request refused")
        )))
    }
}

/// # Errors
/// When the sports API cannot be reached or refuses the request.
pub async fn leagues(http: &reqwest::Client) -> SourceResult<Value> {
    Ok(call(http, "/live/league-tab", &[]).await?["list"].take())
}

/// Fixtures of one league (0 for all), or, when a status or sport is given,
/// fixtures of that kind from yesterday to tomorrow.
///
/// # Errors
/// When the sports API cannot be reached or refuses the request.
pub async fn match_list(
    http: &reqwest::Client,
    league_id: &str,
    status: Option<&str>,
    sport: Option<&str>,
) -> SourceResult<Value> {
    if status.is_none() && sport.is_none() {
        return call(
            http,
            "/live/match-list-v5",
            &[("leagueId", league_id.to_string())],
        )
        .await;
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis());
    let query = [
        ("status", status.unwrap_or("0").to_string()),
        ("matchType", sport.unwrap_or("football").to_string()),
        ("startTime", now.saturating_sub(DAY_MS).to_string()),
        ("endTime", (now + DAY_MS).to_string()),
    ];
    call(http, "/live/match-list-v3", &query).await
}

/// The running commentary of a match.
///
/// # Errors
/// When the sports API cannot be reached or refuses the request.
pub async fn flow(
    http: &reqwest::Client,
    id: &str,
    page_size: u32,
    last_sort: &str,
) -> SourceResult<Value> {
    let query = [
        ("id", id.to_string()),
        ("pageSize", page_size.to_string()),
        ("lastSort", last_sort.to_string()),
    ];
    call(http, "/live/match-flow", &query).await
}

async fn detail(http: &reqwest::Client, id: &str) -> Option<Value> {
    let mut data = call(http, "/sport/detail-v1", &[("matchId", id.to_string())])
        .await
        .ok()?;
    let found = data["match"].take();
    found.is_object().then_some(found)
}

fn team(side: &Value) -> &str {
    side["name"]
        .as_str()
        .or_else(|| side.as_str())
        .unwrap_or("Unknown")
}

/// The live feeds and highlights of a match, found by id or by a name such
/// as `arsenal-chelsea`.
pub async fn streams(http: &reqwest::Client, query: &str) -> Vec<Value> {
    let found = if is_match_id(query) {
        detail(http, query).await
    } else {
        let wanted = query.to_lowercase().replace('-', " ");
        let fixtures = match_list(http, "0", None, None).await.unwrap_or_default();
        let listed = fixtures["list"].as_array().and_then(|fixtures| {
            fixtures.iter().find(|fixture| {
                let (home, away) = (
                    team(&fixture["team1"]).to_lowercase(),
                    team(&fixture["team2"]).to_lowercase(),
                );
                format!("{home} vs {away}").contains(&wanted)
                    || wanted.contains(&home)
                    || wanted.contains(&away)
            })
        });
        match listed {
            Some(fixture) => match fixture["id"].as_str() {
                Some(id) => detail(http, id).await.or_else(|| Some(fixture.clone())),
                None => Some(fixture.clone()),
            },
            None => None,
        }
    };
    let Some(found) = found else {
        return Vec::new();
    };

    let fixture = format!("{} vs {}", team(&found["team1"]), team(&found["team2"]));
    let headers =
        json!({ "User-Agent": USER_AGENT, "Origin": SITE, "Referer": format!("{SITE}/") });
    let live = |label: &str, url: &str| {
        json!({
            "title": format!("{fixture} ({label})"),
            "url": url,
            "quality": "Auto",
            "provider": "Field",
            "source": "aisports",
            "isLive": true,
            "format": if url.contains(".m3u8") { "hls" } else { "mp4" },
            "headers": headers,
        })
    };
    let entries = |key: &str| found[key].as_array().cloned().unwrap_or_default();
    let mut streams = Vec::new();
    if let Some(url) = found["playPath"].as_str().filter(|url| !url.is_empty()) {
        streams.push(live("Main", url));
    }
    for (index, source) in entries("playSource").iter().enumerate() {
        if let Some(url) = source["path"].as_str().filter(|url| !url.is_empty()) {
            let label = source["title"]
                .as_str()
                .filter(|title| !title.is_empty())
                .map(str::to_string);
            streams.push(live(
                &label.unwrap_or_else(|| format!("Channel {}", index + 1)),
                url,
            ));
        }
    }
    for highlight in entries("highlights") {
        if let Some(url) = highlight["path"].as_str().filter(|url| !url.is_empty()) {
            streams.push(json!({
                "title": highlight["title"].as_str().unwrap_or("Highlight"),
                "url": url,
                "quality": "720p",
                "provider": "Stadium",
                "source": "aisports-highlight",
                "isLive": false,
                "duration": highlight["duration"],
            }));
        }
    }
    streams
}
