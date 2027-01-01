//! Film and series embeds that only reveal their stream inside a browser.
//! Each is addressed by TMDB id, so no title search is needed.
//!
//! Written from the Node providers; not yet run against the live sites.

use std::time::Duration;

use serde_json::{json, Value};

use crate::browser::{is_playlist, Chrome, Goal, Seen, Visit, DESKTOP_USER_AGENT};

/// The title a player page is wanted for.
pub struct Title<'a> {
    pub tmdb_id: &'a str,
    pub imdb_id: Option<&'a str>,
    pub movie: bool,
    pub season: u32,
    pub episode: u32,
}

/// A site that shows a player for a TMDB id and asks for one playlist.
pub struct Embed {
    /// The name its on/off setting goes by.
    pub key: &'static str,
    /// The name shown to viewers.
    pub name: &'static str,
    /// Sent as the referer when the player's own request carried none.
    pub referer: &'static str,
    click: &'static [&'static str],
    limit: Duration,
}

const PLAY_BUTTONS: &[&str] = &[
    "#pl_but",
    "#pl_but_background",
    ".play-btn",
    ".vjs-big-play-button",
    "#player_iframe",
];

pub const EMBEDS: [Embed; 4] = [
    Embed {
        key: "vidsrc-embed",
        name: "Nebula",
        referer: "https://cloudnestra.com/",
        click: PLAY_BUTTONS,
        limit: Duration::from_secs(45),
    },
    Embed {
        key: "vidsrc-icu",
        name: "Stellar",
        referer: "https://cloudnestra.com/",
        click: PLAY_BUTTONS,
        limit: Duration::from_secs(25),
    },
    Embed {
        key: "vidsrc-xyz",
        name: "Solar",
        referer: "https://cloudnestra.com/",
        click: PLAY_BUTTONS,
        limit: Duration::from_secs(25),
    },
    Embed {
        key: "vidsrccc-playwright",
        name: "Vertex",
        referer: "https://vidsrc.cc/",
        click: &["#server-btn", ".play-btn", ".vjs-big-play-button"],
        limit: Duration::from_secs(30),
    },
];

impl Embed {
    /// The player page for a title.
    #[must_use]
    pub fn page(&self, title: &Title) -> String {
        let (id, season, episode) = (title.tmdb_id, title.season.max(1), title.episode.max(1));
        match (self.key, title.movie) {
            ("vidsrc-embed", true) => format!("https://vidsrc-embed.ru/embed/movie/{id}"),
            ("vidsrc-embed", false) => {
                format!("https://vidsrc-embed.ru/embed/tv/{id}/{season}/{episode}")
            }
            ("vidsrc-icu", true) => format!("https://vidsrcme.vidsrc.icu/embed/movie?tmdb={id}"),
            ("vidsrc-icu", false) => {
                format!("https://vidsrcme.vidsrc.icu/embed/tv?tmdb={id}&season={season}&episode={episode}")
            }
            ("vidsrc-xyz", true) => format!("https://vidsrc.xyz/embed/movie/{id}"),
            ("vidsrc-xyz", false) => format!("https://vidsrc.xyz/embed/tv/{id}/{season}/{episode}"),
            (_, true) => format!("https://vidsrc.cc/v2/embed/movie/{id}"),
            // This one prefers the IMDb id for series.
            (_, false) => format!(
                "https://vidsrc.cc/v2/embed/tv/{}/{season}/{episode}",
                title.imdb_id.unwrap_or(id)
            ),
        }
    }

    /// Open the player and return the playlist it asks for.
    pub async fn streams(&self, chrome: &Chrome, title: &Title<'_>) -> Vec<Value> {
        let mut visit = Visit::for_playlist(self.page(title));
        visit.click = self.click;
        visit.limit = self.limit;
        match chrome.visit(visit).await {
            Ok(seen) => self.from_seen(&seen),
            Err(error) => {
                tracing::warn!(provider = self.name, %error, "browser lookup failed");
                Vec::new()
            }
        }
    }

    /// The first playlist the player asked for, as a stream.
    #[must_use]
    pub fn from_seen(&self, seen: &Seen) -> Vec<Value> {
        let Some(request) = seen
            .requests
            .iter()
            .find(|request| is_playlist(&request.url))
        else {
            return Vec::new();
        };
        let mut stream = json!({
            "title": format!("{} - Auto", self.name),
            "url": request.url,
            "quality": "Auto",
            "provider": self.name,
            "format": "hls",
            "headers": request.replay_headers(self.referer),
        });
        let subtitles = seen.subtitle_entries();
        if !subtitles.is_empty() {
            stream["subtitles"] = subtitles.into();
        }
        vec![stream]
    }
}

/// The VidRock player page. The page itself asks its API for the sources,
/// with an id only its own script can produce, so the answer is read off
/// the page's traffic instead of being requested directly.
#[must_use]
pub fn vidrock_page(title: &Title) -> String {
    if title.movie {
        format!("https://vidrock.net/movie/{}", title.tmdb_id)
    } else {
        format!(
            "https://vidrock.net/tv/{}/{}/{}",
            title.tmdb_id,
            title.season.max(1),
            title.episode.max(1)
        )
    }
}

fn is_vidrock_answer(url: &str) -> bool {
    url.starts_with("https://vidrock.net/api/movie/")
        || url.starts_with("https://vidrock.net/api/tv/")
}

/// Streams from VidRock ("Luna").
pub async fn vidrock(chrome: &Chrome, title: &Title<'_>) -> Vec<Value> {
    let page = vidrock_page(title);
    let mut visit = Visit::for_playlist(page.clone());
    visit.goal = Goal::Body;
    visit.bodies = is_vidrock_answer;
    visit.limit = Duration::from_secs(20);
    visit.linger = Duration::ZERO;
    match chrome.visit(visit).await {
        Ok(seen) => seen
            .bodies
            .iter()
            .flat_map(|(_, body)| vidrock_streams(body, &page))
            .collect(),
        Err(error) => {
            tracing::warn!(provider = "Luna", %error, "browser lookup failed");
            Vec::new()
        }
    }
}

/// Turn VidRock's answer, an object of named sources, into streams.
#[must_use]
pub fn vidrock_streams(body: &str, page: &str) -> Vec<Value> {
    let Ok(Value::Object(sources)) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    sources
        .values()
        .filter_map(|source| {
            let url = source.get("url")?.as_str()?;
            // This host only ever answered with errors.
            if url.is_empty() || url.contains("67streams.online") {
                return None;
            }
            let hls = url.contains("m3u8");
            let language = source
                .get("language")
                .and_then(Value::as_str)
                .unwrap_or("Unknown");
            Some(json!({
                "title": format!("Luna - {language} - {}", if hls { "HLS" } else { "MP4" }),
                "url": url,
                "quality": "Auto",
                "provider": "Luna",
                "format": if hls { "hls" } else { "mp4" },
                "headers": {
                    "Referer": page,
                    "Origin": "https://vidrock.net",
                    "User-Agent": DESKTOP_USER_AGENT,
                },
            }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::SeenRequest;

    fn series() -> Title<'static> {
        Title {
            tmdb_id: "1399",
            imdb_id: Some("tt0944947"),
            movie: false,
            season: 2,
            episode: 5,
        }
    }

    #[test]
    fn builds_each_player_page() {
        let film = Title {
            tmdb_id: "27205",
            imdb_id: None,
            movie: true,
            season: 0,
            episode: 0,
        };
        let pages: Vec<String> = EMBEDS.iter().map(|embed| embed.page(&film)).collect();
        assert_eq!(pages[0], "https://vidsrc-embed.ru/embed/movie/27205");
        assert_eq!(
            pages[1],
            "https://vidsrcme.vidsrc.icu/embed/movie?tmdb=27205"
        );
        assert_eq!(pages[2], "https://vidsrc.xyz/embed/movie/27205");
        assert_eq!(pages[3], "https://vidsrc.cc/v2/embed/movie/27205");
        assert_eq!(
            EMBEDS[0].page(&series()),
            "https://vidsrc-embed.ru/embed/tv/1399/2/5"
        );
        assert_eq!(
            EMBEDS[3].page(&series()),
            "https://vidsrc.cc/v2/embed/tv/tt0944947/2/5"
        );
        assert_eq!(vidrock_page(&series()), "https://vidrock.net/tv/1399/2/5");
    }

    #[test]
    fn turns_the_first_playlist_into_a_stream() {
        let mut headers = serde_json::Map::new();
        headers.insert("Referer".into(), "https://cloudnestra.com/rcp/abc".into());
        let seen = Seen {
            requests: vec![
                SeenRequest {
                    url: "https://cdn.example/{v1}/master.m3u8".into(),
                    headers: serde_json::Map::new(),
                },
                SeenRequest {
                    url: "https://cdn.example/a/master.m3u8".into(),
                    headers,
                },
            ],
            subtitles: vec!["https://cdn.example/a/en.vtt".into()],
            ..Seen::default()
        };
        let streams = EMBEDS[0].from_seen(&seen);
        assert_eq!(streams.len(), 1);
        assert_eq!(streams[0]["url"], "https://cdn.example/a/master.m3u8");
        assert_eq!(streams[0]["provider"], "Nebula");
        assert_eq!(
            streams[0]["headers"]["Referer"],
            "https://cloudnestra.com/rcp/abc"
        );
        assert_eq!(
            streams[0]["subtitles"][0]["url"],
            "https://cdn.example/a/en.vtt"
        );
        assert!(EMBEDS[0].from_seen(&Seen::default()).is_empty());
    }

    #[test]
    fn reads_vidrock_sources() {
        let body = r#"{"a":{"url":"https://x.example/v.m3u8","language":"English"},
            "b":{"url":"https://67streams.online/v.m3u8"},"c":{"url":null},
            "d":{"url":"https://x.example/v.mp4"}}"#;
        let streams = vidrock_streams(body, "https://vidrock.net/movie/1");
        assert_eq!(streams.len(), 2);
        assert_eq!(streams[0]["title"], "Luna - English - HLS");
        assert_eq!(streams[1]["format"], "mp4");
        assert!(vidrock_streams("not json", "").is_empty());
    }
}
