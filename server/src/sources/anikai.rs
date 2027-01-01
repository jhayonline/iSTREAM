//! Anikai: anime episodes. The episode page picks a server and its player
//! then asks for the playlist.
//!
//! Written from the Node provider; not yet run against the live site.

use std::time::Duration;

use regex::Regex;
use serde_json::{json, Value};

use crate::browser::{is_playlist, Chrome, Seen, Visit};

/// The page that plays one episode, when the show's name is a plain slug.
#[must_use]
pub fn page(slug: &str, episode: u32) -> Option<String> {
    Regex::new(r"^[A-Za-z0-9][A-Za-z0-9_-]*$")
        .ok()?
        .is_match(slug)
        .then(|| format!("https://anikai.to/watch/{slug}?ep={}", episode.max(1)))
}

/// The first playlist the player asked for, as a stream.
#[must_use]
pub fn from_seen(seen: &Seen) -> Vec<Value> {
    seen.requests
        .iter()
        .find(|request| is_playlist(&request.url))
        .map(|request| {
            json!({
                "title": "Anikai - Auto",
                "url": request.url,
                "quality": "Auto",
                "provider": "Anikai",
                "format": "hls",
                "subtitles": seen.subtitle_entries(),
                "headers": request.replay_headers("https://anikai.to/"),
            })
        })
        .into_iter()
        .collect()
}

/// Streams for one episode of a show.
pub async fn streams(chrome: &Chrome, slug: &str, episode: u32) -> Vec<Value> {
    let Some(page) = page(slug, episode) else {
        return Vec::new();
    };
    let mut visit = Visit::for_playlist(page);
    visit.click = &[".server", ".play-btn", ".vjs-big-play-button"];
    visit.limit = Duration::from_secs(35);
    match chrome.visit(visit).await {
        Ok(seen) => from_seen(&seen),
        Err(error) => {
            tracing::warn!(provider = "Anikai", %error, "browser lookup failed");
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_episode_page_for_plain_slugs_only() {
        assert_eq!(
            page("one-piece-100", 0),
            Some("https://anikai.to/watch/one-piece-100?ep=1".into())
        );
        assert_eq!(page("a/b", 1), None);
        assert_eq!(page("a?x=1", 1), None);
    }
}
