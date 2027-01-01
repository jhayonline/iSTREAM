//! KissAsian ("Pearl"): drama episodes. The show and its episode list are
//! plain pages; the stream only appears once the episode's player runs.
//!
//! Written from the Node provider; not yet run against the live site.

use std::time::Duration;

use regex::Regex;
use reqwest::header;
use serde_json::{json, Value};

use crate::browser::{is_playlist, Chrome, Seen, Visit, DESKTOP_USER_AGENT};

const SITE: &str = "https://kissasian.cam";

async fn page(http: &reqwest::Client, url: reqwest::Url) -> Option<String> {
    http.get(url)
        .header(header::USER_AGENT, DESKTOP_USER_AGENT)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .text()
        .await
        .ok()
}

fn squash(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

/// `(slug, title)` of each show on a search page.
#[must_use]
pub fn parse_search(html: &str) -> Vec<(String, String)> {
    let (Ok(article), Ok(link), Ok(heading), Ok(attribute)) = (
        Regex::new(r"(?s)<article.*?</article>"),
        Regex::new(r#"href="https://kissasian\.cam/series/([^"/]+)/""#),
        Regex::new(r"<h[1-6][^>]*>([^<]+)</h[1-6]>"),
        Regex::new(r#"title="([^"]+)""#),
    ) else {
        return Vec::new();
    };
    article
        .find_iter(html)
        .filter_map(|found| {
            let block = found.as_str();
            let slug = link.captures(block)?[1].to_string();
            let title = heading
                .captures(block)
                .or_else(|| attribute.captures(block))?[1]
                .trim()
                .to_string();
            Some((slug, title))
        })
        .collect()
}

/// `(number, address)` of each episode on a show's page, in order.
#[must_use]
pub fn parse_episodes(html: &str, slug: &str) -> Vec<(u32, String)> {
    let (Ok(link), Ok(number)) = (
        Regex::new(r#"href="(https://kissasian\.cam/([^"]*episode-\d+[^"]*)/)""#),
        Regex::new(r"episode-(\d+)"),
    ) else {
        return Vec::new();
    };
    let mut episodes: Vec<(u32, String)> = Vec::new();
    for found in link.captures_iter(html) {
        let (url, path) = (&found[1], &found[2]);
        if !path.contains(slug) || episodes.iter().any(|(_, known)| known == url) {
            continue;
        }
        let parsed = number
            .captures(path)
            .and_then(|n| n[1].parse::<u32>().ok())
            .unwrap_or(0);
        if parsed > 0 {
            episodes.push((parsed, url.to_string()));
        }
    }
    episodes.sort_by_key(|(number, _)| *number);
    episodes
}

fn pick<'a>(results: &'a [(String, String)], title: &str) -> Option<&'a (String, String)> {
    let wanted = squash(title);
    results
        .iter()
        .find(|(_, name)| {
            let name = squash(name);
            !name.is_empty() && (name.contains(&wanted) || wanted.contains(&name))
        })
        .or_else(|| results.first())
}

async fn search(http: &reqwest::Client, query: &str) -> Vec<(String, String)> {
    let Ok(url) = reqwest::Url::parse_with_params(SITE, [("s", query)]) else {
        return Vec::new();
    };
    page(http, url)
        .await
        .map(|html| parse_search(&html))
        .unwrap_or_default()
}

fn is_player_playlist(url: &str) -> bool {
    is_playlist(url) && !url.contains("google") && !url.contains("analytics")
}

/// Every playlist the player asked for, as streams.
#[must_use]
pub fn from_seen(seen: &Seen) -> Vec<Value> {
    let subtitles = seen.subtitle_entries();
    seen.requests
        .iter()
        .filter(|request| is_player_playlist(&request.url))
        .map(|request| {
            json!({
                "title": "Pearl - Auto",
                "url": request.url,
                "quality": "Auto",
                "provider": "Pearl",
                "format": "hls",
                "subtitles": subtitles,
                "headers": { "Referer": format!("{SITE}/"), "User-Agent": DESKTOP_USER_AGENT },
            })
        })
        .collect()
}

/// Streams for one episode of a series, found by its title.
pub async fn streams(
    http: &reqwest::Client,
    chrome: &Chrome,
    title: &str,
    season: u32,
    episode: u32,
) -> Vec<Value> {
    let mut results = if season > 1 {
        search(http, &format!("{title} Season {season}")).await
    } else {
        Vec::new()
    };
    if results.is_empty() {
        results = search(http, title).await;
    }
    let Some((slug, _)) = pick(&results, title) else {
        return Vec::new();
    };
    let Ok(show) = reqwest::Url::parse(&format!("{SITE}/series/{slug}/")) else {
        return Vec::new();
    };
    let episodes = page(http, show)
        .await
        .map(|html| parse_episodes(&html, slug))
        .unwrap_or_default();
    let Some((_, address)) = episodes
        .iter()
        .find(|(number, _)| *number == episode.max(1))
    else {
        return Vec::new();
    };

    let mut visit = Visit::for_playlist(address.clone());
    visit.wanted = is_player_playlist;
    visit.enough = is_player_playlist;
    visit.click = &[
        "video",
        ".vjs-big-play-button",
        ".play-btn",
        ".jw-display-icon-container",
        "#pl_but",
    ];
    visit.limit = Duration::from_secs(40);
    visit.linger = Duration::from_secs(4);
    match chrome.visit(visit).await {
        Ok(seen) => from_seen(&seen),
        Err(error) => {
            tracing::warn!(provider = "Pearl", %error, "browser lookup failed");
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH: &str = r#"<article class="a"><a href="https://kissasian.cam/series/the-glory/" title="ignored">
        <h2 class="t"> The Glory </h2></a></article>
        <article><a href="https://kissasian.cam/series/glory-days/" title="Glory Days"></a></article>
        <article><a href="https://elsewhere.example/x/">x</a></article>"#;

    #[test]
    fn reads_search_results() {
        let results = parse_search(SEARCH);
        assert_eq!(
            results,
            vec![
                ("the-glory".to_string(), "The Glory".to_string()),
                ("glory-days".to_string(), "Glory Days".to_string())
            ]
        );
        assert_eq!(
            pick(&results, "Glory Days").map(|(slug, _)| slug.as_str()),
            Some("glory-days")
        );
        assert_eq!(
            pick(&results, "Unrelated").map(|(slug, _)| slug.as_str()),
            Some("the-glory")
        );
    }

    #[test]
    fn reads_episodes_in_order_without_repeats() {
        let html = r#"<a href="https://kissasian.cam/the-glory-episode-2/">2</a>
            <a href="https://kissasian.cam/the-glory-episode-1/">1</a>
            <a href="https://kissasian.cam/the-glory-episode-1/">1 again</a>
            <a href="https://kissasian.cam/other-show-episode-7/">7</a>"#;
        let episodes = parse_episodes(html, "the-glory");
        assert_eq!(episodes.len(), 2);
        assert_eq!(
            episodes[0],
            (1, "https://kissasian.cam/the-glory-episode-1/".to_string())
        );
    }
}
