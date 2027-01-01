//! KissKH: an Asian drama catalogue.

use std::time::Duration;

use reqwest::header;
use serde_json::{json, Value};

use super::SourceResult;

const API: &str = "https://kisskh.ovh/api";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

async fn get(http: &reqwest::Client, path: &str) -> SourceResult<Value> {
    Ok(http
        .get(format!("{API}{path}"))
        .header(header::USER_AGENT, USER_AGENT)
        .header(header::ACCEPT, "application/json")
        .timeout(Duration::from_secs(15))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

/// Shows whose title matches `query`.
///
/// # Errors
/// When KissKH cannot be reached.
pub async fn search(http: &reqwest::Client, query: &str) -> SourceResult<Value> {
    let query: String = reqwest::Url::parse_with_params("http://x/", [("q", query)])
        .map(|url| url.query().unwrap_or_default().to_string())
        .unwrap_or_default();
    get(http, &format!("/DramaList/Search?{query}")).await
}

/// One page of the catalogue, most recently updated first.
///
/// # Errors
/// When KissKH cannot be reached.
pub async fn latest(http: &reqwest::Client, page: u32) -> SourceResult<Value> {
    let data = get(
        http,
        &format!("/DramaList/List?page={page}&type=0&sub=0&country=0&status=0&order=2"),
    )
    .await?;
    Ok(if data.is_object() {
        data
    } else {
        json!({ "data": [] })
    })
}

/// The id KissKH gives an episode of a show.
pub async fn episode_id(http: &reqwest::Client, show_id: &str, episode: u32) -> Option<u64> {
    let show = get(http, &format!("/DramaList/Drama/{show_id}?is_series=1"))
        .await
        .ok()?;
    find_episode(&show, episode)
}

fn find_episode(show: &Value, episode: u32) -> Option<u64> {
    show.get("episodes")?.as_array()?.iter().find_map(|entry| {
        // Numbers arrive as 1.0, 2.0 and so on.
        let number = entry.get("number")?.as_f64()?.floor();
        ((number - f64::from(episode)).abs() < f64::EPSILON).then(|| entry.get("id")?.as_u64())?
    })
}

/// The page that plays one episode.
#[must_use]
pub fn episode_page(show_id: &str, episode: u32, episode_id: u64) -> String {
    format!("https://kisskh.ovh/Drama/Direct/Episode-{episode}?id={show_id}&ep={episode_id}&page=0&pageSize=100")
}

fn is_episode_answer(url: &str) -> bool {
    url.contains("/api/DramaList/Episode/") || url.contains("/api/Sub/")
}

/// The site answers in JSON, or in base64 wrapped around JSON.
fn decode(body: &str) -> Option<Value> {
    use base64::Engine;
    serde_json::from_str(body).ok().or_else(|| {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(body.trim())
            .ok()?;
        serde_json::from_slice(&bytes).ok()
    })
}

fn subtitle(entry: &Value) -> Option<Value> {
    let url = entry.get("src")?.as_str()?;
    let text = |key: &str| entry.get(key).and_then(Value::as_str);
    let label = text("label")
        .or_else(|| text("lang"))
        .or_else(|| text("land"))
        .unwrap_or("Subtitle");
    let lang: String = text("lang")
        .or_else(|| text("land"))
        .unwrap_or(label)
        .to_lowercase()
        .chars()
        .take(2)
        .collect();
    Some(json!({ "url": url, "label": label, "lang": lang }))
}

/// Streams out of what the episode page was seen receiving: the episode
/// answer names the video, and the subtitle answer lists the captions.
#[must_use]
pub fn streams_from(seen: &crate::browser::Seen, page: &str) -> Vec<Value> {
    let mut videos: Vec<String> = Vec::new();
    let mut subtitles: Vec<Value> = Vec::new();
    for (url, body) in &seen.bodies {
        let Some(data) = decode(body) else { continue };
        if url.contains("/api/Sub/") {
            subtitles.extend(data.as_array().into_iter().flatten().filter_map(subtitle));
            continue;
        }
        for key in ["Video", "ThirdParty"] {
            if let Some(video) = data
                .get(key)
                .and_then(Value::as_str)
                .filter(|video| !video.is_empty())
            {
                if !videos.iter().any(|known| known == video) {
                    videos.push(video.to_string());
                }
            }
        }
        subtitles.extend(
            data.get("Subtitles")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(subtitle),
        );
    }
    videos
        .into_iter()
        .map(|video| {
            let video = if video.starts_with("//") { format!("https:{video}") } else { video };
            let hls = video.contains(".m3u8");
            json!({
                "title": format!("Zenith - Auto ({})", if hls { "HLS" } else { "MP4" }),
                "url": video,
                "quality": "Auto",
                "provider": "Zenith",
                "format": if hls { "hls" } else { "mp4" },
                "subtitles": subtitles,
                "headers": { "Referer": page, "Origin": "https://kisskh.ovh", "User-Agent": USER_AGENT },
            })
        })
        .collect()
}

/// Streams for one episode. The episode answer is only given to the site's
/// own player, so the player page is opened and its traffic is read.
pub async fn episode_streams(
    http: &reqwest::Client,
    chrome: &crate::browser::Chrome,
    show_id: &str,
    episode: u32,
) -> Vec<Value> {
    let Some(id) = episode_id(http, show_id, episode).await else {
        return Vec::new();
    };
    let page = episode_page(show_id, episode, id);
    let mut visit = crate::browser::Visit::for_playlist(page.clone());
    visit.goal = crate::browser::Goal::Body;
    visit.bodies = is_episode_answer;
    visit.limit = Duration::from_secs(30);
    match chrome.visit(visit).await {
        Ok(seen) => streams_from(&seen, &page),
        Err(error) => {
            tracing::warn!(provider = "Zenith", %error, "browser lookup failed");
            Vec::new()
        }
    }
}

/// The show whose title best matches, from a search.
pub async fn find_show(http: &reqwest::Client, title: &str) -> Option<String> {
    let results = search(http, title).await.ok()?;
    let squash = |text: &str| {
        text.to_lowercase()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
    };
    let wanted = squash(title);
    let results = results.as_array()?;
    let best = results
        .iter()
        .find(|show| {
            show.get("title")
                .and_then(Value::as_str)
                .is_some_and(|name| squash(name) == wanted)
        })
        .or_else(|| results.first())?;
    Some(best.get("id")?.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_an_episode_by_number() {
        let show =
            json!({ "episodes": [{ "number": 2.0, "id": 22 }, { "number": 1.0, "id": 11 }] });
        assert_eq!(find_episode(&show, 1), Some(11));
        assert_eq!(find_episode(&show, 3), None);
        assert_eq!(
            episode_page("9", 1, 11),
            "https://kisskh.ovh/Drama/Direct/Episode-1?id=9&ep=11&page=0&pageSize=100"
        );
    }

    #[test]
    fn reads_plain_and_wrapped_answers() {
        use base64::Engine;
        let plain = r#"{"Video":"//cdn.example/ep1.m3u8","Subtitles":[{"src":"https://cdn.example/en.srt","label":"English","land":"en"}]}"#;
        let wrapped = base64::engine::general_purpose::STANDARD
            .encode(r#"{"Video":"https://cdn.example/ep1.mp4"}"#);
        let seen = crate::browser::Seen {
            bodies: vec![
                (
                    "https://kisskh.ovh/api/DramaList/Episode/11.png?kkey=x".into(),
                    plain.into(),
                ),
                (
                    "https://kisskh.ovh/api/DramaList/Episode/11.png?kkey=y".into(),
                    wrapped,
                ),
                (
                    "https://kisskh.ovh/api/Sub/11?kkey=x".into(),
                    r#"[{"src":"https://cdn.example/ko.srt","label":"Korean"}]"#.into(),
                ),
            ],
            ..Default::default()
        };
        let streams = streams_from(&seen, "https://kisskh.ovh/page");
        assert_eq!(streams.len(), 2);
        assert_eq!(streams[0]["url"], "https://cdn.example/ep1.m3u8");
        assert_eq!(streams[0]["format"], "hls");
        assert_eq!(streams[1]["format"], "mp4");
        assert_eq!(streams[0]["subtitles"].as_array().map(Vec::len), Some(2));
        assert_eq!(streams[0]["subtitles"][1]["lang"], "ko");
    }
}
