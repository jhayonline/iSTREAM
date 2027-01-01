//! LiveTV: a schedule of live sport broadcasts, read from its web pages.

use std::time::Duration;

use regex::Regex;
use reqwest::Url;
use serde_json::{json, Value};

use super::{SourceError, SourceResult};

const SITE: &str = "https://livetv.sx";
const HOST: &str = "livetv.sx";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

async fn page(http: &reqwest::Client, url: &str) -> SourceResult<String> {
    Ok(http
        .get(url)
        .header("User-Agent", USER_AGENT)
        .header("Referer", SITE)
        .header("Accept-Language", "en-US,en;q=0.9")
        .timeout(Duration::from_secs(10))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?)
}

fn pattern(source: &str) -> SourceResult<Regex> {
    Regex::new(source).map_err(|error| SourceError(error.to_string()))
}

/// The text of a fragment of markup: tags dropped, entities decoded.
fn plain(fragment: &str) -> String {
    let mut text = String::new();
    let mut in_tag = false;
    for c in fragment.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => text.push(c),
            _ => {}
        }
    }
    let entities = [
        ("&ndash;", "–"),
        ("&mdash;", "—"),
        ("&nbsp;", " "),
        ("&quot;", "\""),
        ("&#39;", "'"),
        ("&amp;", "&"),
    ];
    for (entity, replacement) in entities {
        text = text.replace(entity, replacement);
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The value of an attribute, quoted or bare.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let re = Regex::new(&format!(
        r#"(?i)\b{name}\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s>]+))"#
    ))
    .ok()?;
    let found = re.captures(tag)?;
    (1..=3)
        .find_map(|group| found.get(group))
        .map(|value| value.as_str().to_string())
}

fn absolute(address: &str) -> String {
    if address.starts_with("//") {
        format!("https:{address}")
    } else if address.starts_with('/') {
        format!("{SITE}{address}")
    } else {
        address.to_string()
    }
}

/// The markup of the innermost `<tag>…</tag>` around a position.
fn enclosing<'a>(html: &'a str, at: usize, tag: &str) -> &'a str {
    let start = html[..at].rfind(&format!("<{tag}")).unwrap_or(0);
    let end = html[at..]
        .find(&format!("</{tag}>"))
        .map_or(html.len(), |offset| at + offset);
    &html[start..end]
}

fn parse_sports(html: &str) -> SourceResult<Vec<Value>> {
    let links =
        pattern(r#"(?s)<a[^>]*href="(/enx/allupcomingsports/([^/"]+)/?)"[^>]*>\s*(<img[^>]*>)"#)?;
    Ok(links
        .captures_iter(html)
        .map(|link| {
            let image = &link[3];
            json!({
                "id": &link[2],
                "title": attribute(image, "title"),
                "url": format!("{SITE}{}", &link[1]),
                "icon": attribute(image, "src").map(|src| absolute(&src)),
            })
        })
        .collect())
}

fn parse_matches(html: &str) -> SourceResult<Vec<Value>> {
    let links = pattern(r#"(?s)<a[^>]*href="(/enx/eventinfo/((\d+)[^/"]*)/?)"[^>]*>(.*?)</a>"#)?;
    let described = pattern(r#"(?s)class="evdesc"[^>]*>(.*?)</span>"#)?;
    let mut matches: Vec<Value> = Vec::new();
    for link in links.captures_iter(html) {
        // Each fixture is linked twice: once by name, once by an icon.
        let title = plain(&link[4]);
        let url = format!("{SITE}{}", &link[1]);
        if title.is_empty() || matches.iter().any(|known| known["url"] == url.as_str()) {
            continue;
        }
        let at = link.get(0).map_or(0, |found| found.start());
        let row = enclosing(html, at, "table");
        matches.push(json!({
            "slug": &link[2],
            "title": title,
            "url": url,
            "timeText": described.captures(row).map(|found| plain(&found[1])).unwrap_or_default(),
            "isLive": row.contains("live.gif"),
            "id": &link[3],
        }));
    }
    Ok(matches)
}

fn parse_variants(html: &str) -> SourceResult<Vec<Value>> {
    let links = pattern(r#"(?s)<a[^>]*href="([^"]*/webplayer\d*\.php[^"]*)"[^>]*>(.*?)</a>"#)?;
    let flag = pattern(r"<img[^>]*/img/(?:lang|linkflag)/[^>]*>")?;
    let bitrate = pattern(r#"(?s)<td[^>]*class="bitrate"[^>]*>(.*?)</td>"#)?;
    let mut variants: Vec<Value> = Vec::new();
    for link in links.captures_iter(html) {
        // Each broadcast is linked twice: a play button and a pop-out.
        let url = absolute(&link[1].replace("&amp;", "&"));
        if variants.iter().any(|known| known["url"] == url.as_str()) {
            continue;
        }
        let at = link.get(0).map_or(0, |found| found.start());
        let row = enclosing(html, at, "tr");
        let title = plain(&link[2]);
        let quality = match bitrate.captures(row) {
            Some(cell) => plain(&cell[1]),
            None => row
                .split("<td")
                .nth(4)
                .map(|cell| plain(&format!("<td{cell}")))
                .unwrap_or_default(),
        };
        let language = flag
            .find(row)
            .and_then(|image| attribute(image.as_str(), "title"));
        variants.push(json!({
            "title": if title.is_empty() { format!("Stream {}", variants.len() + 1) } else { title },
            "url": url,
            "quality": quality,
            "language": language.unwrap_or_else(|| "Unknown".into()),
            "isLive": true,
        }));
    }
    Ok(variants)
}

/// The sports the schedule is divided into.
///
/// # Errors
/// When the site cannot be reached.
pub async fn sports(http: &reqwest::Client) -> SourceResult<Vec<Value>> {
    parse_sports(&page(http, &format!("{SITE}/enx/")).await?)
}

/// Upcoming and live fixtures, of one sport or of all.
///
/// # Errors
/// When the site cannot be reached.
pub async fn matches(http: &reqwest::Client, sport_id: Option<&str>) -> SourceResult<Vec<Value>> {
    let url = match sport_id
        .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric()))
    {
        Some(id) => format!("{SITE}/enx/allupcomingsports/{id}/"),
        None => format!("{SITE}/enx/allupcoming/"),
    };
    parse_matches(&page(http, &url).await?)
}

/// Whether an address is a page of this site; nothing else is fetched.
#[must_use]
pub fn is_own_page(address: &str) -> bool {
    Url::parse(address).is_ok_and(|url| {
        url.scheme() == "https"
            && url
                .host_str()
                .is_some_and(|host| host == HOST || host.ends_with(&format!(".{HOST}")))
    })
}

/// The broadcasts offered for one fixture: links to player pages, not yet
/// playable streams.
///
/// # Errors
/// When the address is not a page of this site, or it cannot be reached.
pub async fn variants(http: &reqwest::Client, match_url: &str) -> SourceResult<Vec<Value>> {
    if !is_own_page(match_url) {
        return Err(SourceError("not a LiveTV fixture address".into()));
    }
    parse_variants(&page(http, match_url).await?)
}

/// Addresses in a page that a player is embedded from; adverts and the
/// site's own link bar are left out.
fn parse_embeds(html: &str) -> SourceResult<Vec<String>> {
    let frames = pattern(r#"(?i)<iframe[^>]*\bsrc\s*=\s*["']([^"']+)["']"#)?;
    Ok(frames
        .captures_iter(html)
        .map(|frame| absolute(frame[1].trim()))
        .filter(|address| !address.contains("getbanner") && !address.contains("/player/links"))
        .filter(|address| !address.contains(['+', ' ', '\n']))
        .collect())
}

/// Playlist addresses written out in a page.
fn parse_playlists(html: &str) -> SourceResult<Vec<String>> {
    let playlists = pattern(r#"(?:https?:)?//[^"'\s\\<>]+\.m3u8[^"'\s\\<>]*"#)?;
    let mut found: Vec<String> = Vec::new();
    for playlist in playlists.find_iter(html) {
        let address = absolute(playlist.as_str());
        if !found.contains(&address) {
            found.push(address);
        }
    }
    Ok(found)
}

/// How many embedded players of one broadcast are looked into.
const EMBEDS_TRIED: usize = 3;

/// The playlists behind a broadcast's player page. The player is embedded
/// from another host, so `outside` must be a client that refuses internal
/// addresses.
///
/// # Errors
/// When the address is not a page of this site, a page cannot be reached,
/// or no playlist is written out in the embedded player.
pub async fn resolve(
    http: &reqwest::Client,
    outside: &reqwest::Client,
    player_url: &str,
) -> SourceResult<Vec<String>> {
    if !is_own_page(player_url) {
        return Err(SourceError("not a LiveTV broadcast address".into()));
    }
    let player = page(http, player_url).await?;
    let mut playlists = parse_playlists(&player)?;
    for embed in parse_embeds(&player)?.into_iter().take(EMBEDS_TRIED) {
        if !playlists.is_empty() {
            break;
        }
        let allowed = Url::parse(&embed).is_ok_and(|url| {
            matches!(url.scheme(), "http" | "https") && !crate::streams::proxy::is_internal(&url)
        });
        if !allowed {
            continue;
        }
        let fetched = outside
            .get(&embed)
            .header("User-Agent", USER_AGENT)
            .header("Referer", format!("{SITE}/"))
            .timeout(Duration::from_secs(10))
            .send()
            .await;
        if let Ok(response) = fetched {
            if let Ok(html) = response.text().await {
                playlists = parse_playlists(&html)?;
            }
        }
    }
    if playlists.is_empty() {
        return Err(SourceError(
            "No stream address on the broadcast page".into(),
        ));
    }
    Ok(playlists)
}

/// Sports searched, in order, when a fixture is looked up by name.
const SEARCHED_SPORTS: [&str; 4] = ["1", "2", "3", "4"];
/// Broadcasts opened for a fixture found by name.
const BROADCASTS_OPENED: usize = 2;

fn letters(text: &str) -> String {
    text.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Streams for the first fixture whose title contains `query`.
pub async fn streams(http: &reqwest::Client, outside: &reqwest::Client, query: &str) -> Vec<Value> {
    let wanted = letters(query);
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut fixture = None;
    for sport in SEARCHED_SPORTS {
        let listed = matches(http, Some(sport)).await.unwrap_or_default();
        fixture = listed.into_iter().find(|fixture| {
            letters(fixture["title"].as_str().unwrap_or_default()).contains(&wanted)
        });
        if fixture.is_some() {
            break;
        }
    }
    let Some(fixture) = fixture else {
        return Vec::new();
    };
    let (title, url) = (
        fixture["title"].as_str().unwrap_or_default(),
        fixture["url"].as_str().unwrap_or_default(),
    );
    let mut streams = Vec::new();
    for variant in variants(http, url)
        .await
        .unwrap_or_default()
        .iter()
        .take(BROADCASTS_OPENED)
    {
        let Ok(playlists) =
            resolve(http, outside, variant["url"].as_str().unwrap_or_default()).await
        else {
            continue;
        };
        for playlist in playlists {
            streams.push(json!({
                "title": format!("[LiveTV] {title} - {} (Auto)", variant["language"].as_str().unwrap_or("Unknown")),
                "url": playlist,
                "quality": "Auto",
                "format": "hls",
                "isLive": true,
                "provider": "Arena",
                "source": "livetv.sx",
            }));
        }
    }
    streams
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_sports_and_fixtures_from_markup() {
        let html = r#"<td><a href="/enx/allupcomingsports/1/"><img id="s1" title="Football" width=34 src="//cdn.example/img/sport1.gif"></a></td>
            <table width="100%"><tr><td> <a class="live" href="/enx/eventinfo/818_a_b/">Renegades &ndash;  Sixers</a><br>
            <a class="live" href="/enx/eventinfo/818_a_b/"><img src=//cdn.example/img/live.gif></a>
            <span class="evdesc">6:00 (Australia. BBL)</span> </td></tr></table>
            <table><tr><td><a href="/enx/eventinfo/900_c_d/">C &amp; D</a> <span class="evdesc">Today at 9:00</span></td></tr></table>"#;
        let sports = parse_sports(html).unwrap();
        assert_eq!(
            sports[0],
            json!({ "id": "1", "title": "Football", "url": "https://livetv.sx/enx/allupcomingsports/1/", "icon": "https://cdn.example/img/sport1.gif" })
        );

        let matches = parse_matches(html).unwrap();
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0]["title"], "Renegades – Sixers");
        assert_eq!(matches[0]["id"], "818");
        assert_eq!(matches[0]["slug"], "818_a_b");
        assert_eq!(matches[0]["timeText"], "6:00 (Australia. BBL)");
        assert_eq!(matches[0]["isLive"], true);
        assert_eq!(matches[1]["title"], "C & D");
        assert_eq!(matches[1]["isLive"], false);
    }

    #[test]
    fn reads_broadcast_links_from_markup() {
        let html = r#"<table><tr><td><img title="English" src="//cdn.example/img/linkflag/2.png"></td>
            <td class="bitrate" title="Bit Rate (Kbps)"><span style="color: #c00;">HD</span></td>
            <td><a OnClick="show(1); return false;" href="/webplayer2.php?t=a&amp;c=1"><img alt="Play" src="//cdn.example/img/play.gif"></a></td>
            <td><a title="Pop out" href="/webplayer2.php?t=a&amp;c=1"><img alt="WebPlayer"></a></td></tr>
            <tr><td><img src="/img/lang/de.gif" title="German"></td><td>1</td><td>2</td><td>720p</td>
            <td><a href="//cdn.livetv.sx/webplayer.php?t=b">Watch</a></td></tr></table>"#;
        let variants = parse_variants(html).unwrap();
        assert_eq!(variants.len(), 2);
        assert_eq!(
            variants[0]["url"],
            "https://livetv.sx/webplayer2.php?t=a&c=1"
        );
        assert_eq!(variants[0]["language"], "English");
        assert_eq!(variants[0]["quality"], "HD");
        assert_eq!(variants[0]["title"], "Stream 1");
        assert_eq!(
            variants[1]["url"],
            "https://cdn.livetv.sx/webplayer.php?t=b"
        );
        assert_eq!(variants[1]["language"], "German");
        assert_eq!(variants[1]["quality"], "720p");
        assert_eq!(variants[1]["title"], "Watch");
    }

    #[test]
    fn finds_the_embedded_player_and_its_playlist() {
        let player = r#"<iframe src="//ads.example/getbanner.php?zone_id=120" width="728">
            <iframe allowFullScreen src="//emb.example/p2p/?id=7" width="700">
            <iframe src='//livetv.example/player/links/en/1?t=" + Math.floor(1) + "'>"#;
        assert_eq!(
            parse_embeds(player).unwrap(),
            vec!["https://emb.example/p2p/?id=7"]
        );

        let embed = r#"pl.init('//a1.example/hls/s7/index.m3u8?cst=abc');
            window.p = {"stream":"//a1.example/hls/s7/index.m3u8?cst=abc","tracker":"wss://t.example/x"}"#;
        assert_eq!(
            parse_playlists(embed).unwrap(),
            vec!["https://a1.example/hls/s7/index.m3u8?cst=abc"]
        );
    }

    #[test]
    fn only_fetches_its_own_pages() {
        assert!(is_own_page("https://livetv.sx/enx/eventinfo/1_a_b/"));
        assert!(is_own_page("https://cdn.livetv.sx/x"));
        assert!(!is_own_page("http://livetv.sx/enx/"));
        assert!(!is_own_page("https://livetv.sx.evil.example/"));
        assert!(!is_own_page("http://127.0.0.1:5432/"));
    }
}
