//! MovieBox: the main catalogue, and direct MP4/HLS streams for its titles.
//!
//! The API answers anonymous catalogue requests, and every answer carries a
//! guest identity in its `x-user` header. Search and playback need that
//! identity sent back, so it is picked up from the first answer and reused.

use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use loco_rs::prelude::*;
use reqwest::{header, Method};
use serde::Serialize;
use serde_json::{json, Map, Value};
use tokio::sync::RwLock;

use super::{SourceError, SourceResult};

const API: &str = "https://h5-api.aoneroom.com/wefeed-h5api-bff";
const HOME_TTL: Duration = Duration::from_secs(300);
const PAGE_SIZE: u32 = 28;

const USER_AGENTS: [&str; 4] = [
    "Mozilla/5.0 (Linux; Android 13; SM-S911B) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/116.0.0.0 Mobile Safari/537.36",
    "Mozilla/5.0 (Linux; Android 12; Pixel 6) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/115.0.0.0 Mobile Safari/537.36",
    "Mozilla/5.0 (iPhone; CPU iPhone OS 16_6 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/16.6 Mobile/15E148 Safari/604.1",
    "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/144.0.0.0 Safari/537.36",
];
const DESKTOP_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";

/// Hosts that serve the playback endpoint, tried in order when one is
/// region-blocked or down.
const PLAY_HOSTS: [&str; 4] = [
    "h5-api.aoneroom.com",
    "movibox.net",
    "123movienow.cc",
    "moviebox.to",
];
const TIMEZONES: [&str; 2] = ["Pacific/Pago_Pago", "Asia/Hong_Kong"];
const DEFAULT_TIMEZONE: &str = "Europe/Berlin";

/// Sections of the home page that make up the "discover" view.
const DISCOVER_TITLES: [&str; 12] = [
    "Popular Series",
    "Popular Movie",
    "🔥Hot Short TV",
    "SA Drama",
    "Thai-Drama",
    "💓Teen Romance 💓",
    "Turkish Drama",
    "C-Drama",
    "K-Drama",
    "Western TV",
    "Movie/TV Series",
    "Must-watch Black Shows",
];

/// One title, in the shape the web client reads.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: Value,
    pub title: Value,
    pub description: Value,
    pub cover: Value,
    pub rating: Value,
    pub release_date: Value,
    pub detail_path: Value,
    pub genre: Value,
    #[serde(rename = "type")]
    pub kind: &'static str,
    pub subject_type: Value,
    /// Filled in for hero slides only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trailer: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stills: Option<Value>,
    #[serde(rename = "isTMDB", skip_serializing_if = "Option::is_none")]
    pub is_tmdb: Option<bool>,
}

impl Item {
    fn from_subject(subject: &Value) -> Self {
        Self {
            id: subject["subjectId"].clone(),
            title: subject["title"].clone(),
            description: subject["description"].clone(),
            cover: subject["cover"]["url"].clone(),
            rating: subject["imdbRatingValue"].clone(),
            release_date: subject["releaseDate"].clone(),
            detail_path: subject["detailPath"].clone(),
            genre: subject["genre"].clone(),
            kind: if subject["subjectType"] == 1 {
                "movie"
            } else {
                "tv"
            },
            subject_type: subject["subjectType"].clone(),
            trailer: None,
            stills: None,
            is_tmdb: None,
        }
    }

    #[must_use]
    pub fn rating_value(&self) -> f64 {
        match &self.rating {
            Value::String(text) => text.parse().unwrap_or(0.0),
            other => other.as_f64().unwrap_or(0.0),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Section {
    pub title: String,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Home {
    pub platforms: Value,
    pub sections: Vec<Section>,
}

/// One page of a filtered or searched list.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    #[serde(skip_serializing_if = "Value::is_null")]
    pub page: Value,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub has_next: Value,
    #[serde(skip_serializing_if = "Value::is_null")]
    pub total: Value,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, Default)]
pub struct Filter {
    pub page: u32,
    pub per_page: u32,
    pub channel_id: u32,
    pub genre: Option<String>,
    pub country: Option<String>,
    pub year: Option<String>,
    pub sort: Option<String>,
}

/// Per-request options that come from the admin-editable settings.
#[derive(Debug, Clone)]
pub struct Options {
    pub host: String,
    pub user_agent: Option<String>,
}

#[derive(Debug, Clone)]
struct Guest {
    /// The `x-user` header value, sent back verbatim.
    header: String,
    token: String,
}

pub struct MovieBox {
    http: reqwest::Client,
    guest: RwLock<Option<Guest>>,
    home: RwLock<Option<(Instant, Home)>>,
    turn: AtomicUsize,
}

impl MovieBox {
    /// # Errors
    /// When the HTTP client cannot be built.
    pub fn new() -> SourceResult<Self> {
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(45))
                .build()?,
            guest: RwLock::new(None),
            home: RwLock::new(None),
            turn: AtomicUsize::new(0),
        })
    }

    /// The instance registered at boot.
    ///
    /// # Errors
    /// When the app booted without registering it.
    pub fn from_context(ctx: &AppContext) -> Result<Arc<Self>> {
        ctx.shared_store
            .get::<Arc<Self>>()
            .ok_or_else(|| Error::string("MovieBox client is not registered"))
    }

    #[must_use]
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    fn user_agent<'a>(&self, options: &'a Options) -> &'a str {
        options.user_agent.as_deref().unwrap_or_else(|| {
            USER_AGENTS[self.turn.fetch_add(1, Ordering::Relaxed) % USER_AGENTS.len()]
        })
    }

    /// One request, with the guest identity attached when there is one.
    async fn send(
        &self,
        options: &Options,
        method: Method,
        url: &str,
        body: Option<&Value>,
        referer: Option<&str>,
        timezone: &str,
    ) -> SourceResult<Value> {
        let guest = self.guest.read().await.clone();
        let origin = format!("https://{}", options.host);
        let mut request = self
            .http
            .request(method, url)
            .header(header::ACCEPT, "application/json")
            .header(header::USER_AGENT, self.user_agent(options))
            .header(
                header::REFERER,
                referer.map_or_else(|| format!("{origin}/"), str::to_string),
            )
            .header(header::ORIGIN, origin)
            .header("x-client-info", json!({ "timezone": timezone }).to_string());
        if let Some(guest) = &guest {
            request = request
                .header("x-user", &guest.header)
                .bearer_auth(&guest.token)
                .header(header::COOKIE, format!("token={}", guest.token));
        }
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await?;

        if guest.is_none() {
            if let Some(found) = guest_from(response.headers()) {
                *self.guest.write().await = Some(found);
            }
        }
        let text = response.text().await?;
        serde_json::from_str(&text)
            .map_err(|_| SourceError("MovieBox answered with something other than JSON".into()))
    }

    /// The payload of a successful call. Fetches a guest identity first when
    /// there is none, and once more when the API says it has expired.
    async fn call(
        &self,
        options: &Options,
        method: Method,
        url: &str,
        body: Option<&Value>,
        referer: Option<&str>,
        timezone: &str,
    ) -> SourceResult<Value> {
        if self.guest.read().await.is_none() {
            self.sign_in_as_guest(options).await;
        }
        let mut reply = self
            .send(options, method.clone(), url, body, referer, timezone)
            .await?;
        if reply["message"] == "invalid token" {
            *self.guest.write().await = None;
            self.sign_in_as_guest(options).await;
            reply = self
                .send(options, method, url, body, referer, timezone)
                .await?;
        }
        if reply["code"] == 0 {
            Ok(reply["data"].take())
        } else {
            let message = reply["message"].as_str().unwrap_or("request failed");
            Err(SourceError(format!("MovieBox: {message}")))
        }
    }

    async fn get(&self, options: &Options, path: &str) -> SourceResult<Value> {
        self.call(
            options,
            Method::GET,
            &format!("{API}/{path}"),
            None,
            None,
            DEFAULT_TIMEZONE,
        )
        .await
    }

    async fn post(&self, options: &Options, path: &str, body: &Value) -> SourceResult<Value> {
        self.call(
            options,
            Method::POST,
            &format!("{API}/{path}"),
            Some(body),
            None,
            DEFAULT_TIMEZONE,
        )
        .await
    }

    /// Any anonymous request yields a guest identity; the home page is the
    /// cheapest one that always answers.
    async fn sign_in_as_guest(&self, options: &Options) {
        let url = format!("{API}/home?host={}", options.host);
        if let Err(error) = self
            .send(options, Method::GET, &url, None, None, DEFAULT_TIMEZONE)
            .await
        {
            tracing::warn!(%error, "could not get a MovieBox guest identity");
        }
    }

    /// The home page: a list of titled rails.
    ///
    /// # Errors
    /// When MovieBox cannot be reached or refuses the request.
    pub async fn home(&self, options: &Options) -> SourceResult<Home> {
        if let Some((at, home)) = self.home.read().await.as_ref() {
            if at.elapsed() < HOME_TTL {
                return Ok(home.clone());
            }
        }
        let mut data = self
            .get(options, &format!("home?host={}", options.host))
            .await?;
        let sections = list(&data["operatingList"])
            .iter()
            .map(|section| {
                let subjects = if section["subjects"].is_array() {
                    &section["subjects"]
                } else {
                    &section["subjectList"]
                };
                Section {
                    title: section["title"].as_str().unwrap_or_default().to_string(),
                    items: list(subjects).iter().map(Item::from_subject).collect(),
                }
            })
            .filter(|section| !section.items.is_empty())
            .collect();
        let home = Home {
            platforms: data["platformList"].take(),
            sections,
        };
        *self.home.write().await = Some((Instant::now(), home.clone()));
        Ok(home)
    }

    /// The home rails worth browsing, or all of them when few match.
    ///
    /// # Errors
    /// When the home page cannot be fetched.
    pub async fn discover(&self, options: &Options) -> SourceResult<Vec<Section>> {
        let sections = self.home(options).await?.sections;
        let matched: Vec<Section> = sections
            .iter()
            .filter(|section| {
                let title = section.title.to_lowercase();
                DISCOVER_TITLES
                    .iter()
                    .any(|wanted| title.contains(&wanted.to_lowercase()))
            })
            .cloned()
            .collect();
        Ok(if matched.len() > 1 { matched } else { sections })
    }

    /// The items of the first home rail whose title contains `title`.
    ///
    /// # Errors
    /// When the home page cannot be fetched.
    pub async fn section(&self, options: &Options, title: &str) -> SourceResult<Vec<Item>> {
        let wanted = title.to_lowercase();
        Ok(self
            .home(options)
            .await?
            .sections
            .into_iter()
            .find(|section| section.title.to_lowercase().contains(&wanted))
            .map(|section| section.items)
            .unwrap_or_default())
    }

    /// # Errors
    /// When MovieBox cannot be reached or refuses the request.
    pub async fn trending(&self, options: &Options, page: u32) -> SourceResult<Vec<Item>> {
        let data = self
            .get(options, &format!("subject/trending?page={page}&perPage=18"))
            .await?;
        Ok(items(&data))
    }

    /// Everything MovieBox knows about one title, or `None` when it has no
    /// such title.
    ///
    /// # Errors
    /// When MovieBox cannot be reached.
    pub async fn detail(
        &self,
        options: &Options,
        detail_path: &str,
    ) -> SourceResult<Option<Value>> {
        match self
            .get(
                options,
                &format!("detail?detailPath={}", encode(detail_path)),
            )
            .await
        {
            Ok(data) => Ok(Some(data)),
            Err(SourceError(message)) if message.contains("not found") => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// # Errors
    /// When MovieBox cannot be reached or refuses the request.
    pub async fn filter(&self, options: &Options, filter: &Filter) -> SourceResult<Page> {
        let all = || "All".to_string();
        let body = json!({
            "page": filter.page.max(1),
            "perPage": if filter.per_page == 0 { PAGE_SIZE } else { filter.per_page },
            "channelId": if filter.channel_id == 0 { 2 } else { filter.channel_id },
            "genre": filter.genre.clone().unwrap_or_else(all),
            "country": filter.country.clone().unwrap_or_else(all),
            "year": filter.year.clone().unwrap_or_else(all),
            "sort": filter.sort.clone().unwrap_or_else(|| "ForYou".to_string()),
            "tabId": 0,
            "classify": "All",
        });
        let data = self.post(options, "subject/filter", &body).await?;
        Ok(Page {
            page: data["pager"]["page"].clone(),
            has_next: data["pager"]["hasMore"].clone(),
            total: Value::Null,
            items: items(&data),
        })
    }

    /// A filtered listing with the request body built by the caller, for the
    /// sister sites that filter on different fields. Returns the raw payload.
    ///
    /// # Errors
    /// When MovieBox cannot be reached or refuses the request.
    pub async fn filter_with(&self, options: &Options, body: &Value) -> SourceResult<Value> {
        self.post(options, "subject/filter", body).await
    }

    /// A search with the request body built by the caller. Returns the raw
    /// payload.
    ///
    /// # Errors
    /// When MovieBox cannot be reached or refuses the request.
    pub async fn search_with(&self, options: &Options, body: &Value) -> SourceResult<Value> {
        self.post(options, "subject/search", body).await
    }

    /// Everything known about the title with this numeric id.
    ///
    /// # Errors
    /// When MovieBox cannot be reached or has no such title.
    pub async fn detail_by_id(&self, options: &Options, subject_id: &str) -> SourceResult<Value> {
        self.get(
            options,
            &format!("detail?subjectId={}&lang=en", encode(subject_id)),
        )
        .await
    }

    /// `kind`: 0 for everything, 1 for movies, 2 for series.
    ///
    /// # Errors
    /// When MovieBox cannot be reached or refuses the request.
    pub async fn search(
        &self,
        options: &Options,
        keyword: &str,
        page: u32,
        kind: u32,
    ) -> SourceResult<Page> {
        let body = json!({
            "keyword": keyword,
            "page": page.max(1),
            "perPage": PAGE_SIZE,
            "subjectType": kind,
        });
        let data = self.post(options, "subject/search", &body).await?;
        Ok(Page {
            page: data["pager"]["page"].clone(),
            has_next: data["pager"]["hasMore"].clone(),
            total: data["pager"]["totalCount"].clone(),
            items: items(&data),
        })
    }

    /// The playable sources of a movie (`season` and `episode` both 0) or of
    /// one episode. `None` when no host would serve them.
    pub async fn streams(
        &self,
        options: &Options,
        subject_id: &str,
        detail_path: &str,
        season: u32,
        episode: u32,
    ) -> Option<Value> {
        let kind = if season == 0 && episode == 0 {
            "movie"
        } else {
            "series"
        };
        for (index, host) in PLAY_HOSTS.iter().enumerate() {
            // The first host gets one try; the fallbacks also get a second timezone.
            let timezones = if index == 0 {
                &TIMEZONES[..1]
            } else {
                &TIMEZONES[..]
            };
            for timezone in timezones {
                let referer = play_referer(host, subject_id, detail_path, kind);
                let url = format!(
                    "https://{host}/wefeed-h5api-bff/subject/play?subjectId={subject_id}&se={season}&ep={episode}&detailPath={}",
                    encode(detail_path)
                );
                match self
                    .call(options, Method::GET, &url, None, Some(&referer), timezone)
                    .await
                {
                    Ok(data) => return Some(data),
                    Err(error) => {
                        tracing::warn!(host, timezone, %error, "MovieBox playback lookup failed")
                    }
                }
            }
        }
        None
    }

    /// Subtitle tracks for one stream. Empty when there are none or the
    /// lookup fails: a title is still watchable without them.
    pub async fn captions(
        &self,
        options: &Options,
        subject_id: &str,
        detail_path: &str,
        stream_id: &str,
    ) -> Vec<Value> {
        let path = format!(
            "subject/caption?format=MP4&id={stream_id}&subjectId={subject_id}&detailPath={}",
            encode(detail_path)
        );
        match self.get(options, &path).await {
            Ok(data) => list(&data["captions"]).to_vec(),
            Err(error) => {
                tracing::warn!(%error, "MovieBox caption lookup failed");
                Vec::new()
            }
        }
    }

    /// The playable sources of a title as stream entries, labelled with the
    /// public name of the provider that asked. Empty when there is nothing to
    /// play, including when only the stand-in clip was offered.
    pub async fn stream_list(
        &self,
        options: &Options,
        label: &str,
        subject_id: &str,
        detail_path: &str,
        season: u32,
        episode: u32,
    ) -> Vec<Value> {
        let Some(data) = self
            .streams(options, subject_id, detail_path, season, episode)
            .await
        else {
            return Vec::new();
        };
        let sources = |key: &str| data[key].as_array().cloned().unwrap_or_default();
        let (mut files, playlists) = (sources("streams"), sources("hls"));
        files.retain(|file| !is_preview_clip(file));
        let Some(first) = files.first().or_else(|| playlists.first()) else {
            return Vec::new();
        };

        let subtitles: Vec<Value> = self
            .captions(
                options,
                subject_id,
                detail_path,
                first["id"].as_str().unwrap_or_default(),
            )
            .await
            .iter()
            .map(|caption| {
                json!({
                    "url": caption["url"],
                    "lang": caption["lan"].as_str().unwrap_or("en"),
                    "label": caption["lanName"].as_str().unwrap_or("English"),
                })
            })
            .collect();
        let kind = if season == 0 && episode == 0 {
            "movie"
        } else {
            "series"
        };
        let headers = Self::stream_headers(
            options,
            &play_referer("movibox.net", subject_id, detail_path, kind),
        );
        let entry = |title: String, source: &Value, quality: String, format: &str| {
            let mut entry = json!({
                "title": title,
                "url": source["url"],
                "quality": quality,
                "format": format,
                "provider": label,
                "headers": headers,
            });
            if !subtitles.is_empty() {
                entry["subtitles"] = subtitles.clone().into();
            }
            entry
        };

        let mut list = Vec::new();
        for file in &files {
            let height = match &file["resolutions"] {
                Value::String(height) => height.clone(),
                Value::Number(height) => height.to_string(),
                _ => String::new(),
            };
            if height.is_empty() {
                list.push(entry(
                    format!("{label} (MP4)"),
                    file,
                    "Auto".to_string(),
                    "mp4",
                ));
            } else {
                list.push(entry(
                    format!("{label} - {height}p (MP4)"),
                    file,
                    format!("{height}p"),
                    "mp4",
                ));
            }
        }
        for playlist in &playlists {
            list.push(entry(
                format!("{label} - Auto (HLS)"),
                playlist,
                "Auto".to_string(),
                "hls",
            ));
        }
        list
    }

    /// The best search hit for a title, as `(subject id, detail path)`:
    /// an exact title of the right kind if there is one, else the first hit.
    pub async fn find_title(
        &self,
        options: &Options,
        title: &str,
        kind: u32,
    ) -> Option<(String, String)> {
        let page = self.search(options, title, 1, kind).await.ok()?;
        let wanted = squash(title);
        let exact = page.items.iter().find(|item| {
            squash(item.title.as_str().unwrap_or_default()) == wanted && item.subject_type == kind
        });
        let item = exact.or_else(|| page.items.first())?;
        Some((
            item.id.as_str()?.to_string(),
            item.detail_path.as_str()?.to_string(),
        ))
    }

    /// Headers a player or proxy must send for the stream URLs to answer.
    #[must_use]
    pub fn stream_headers(options: &Options, referer: &str) -> Map<String, Value> {
        let mut headers = Map::new();
        headers.insert("Accept".into(), "*/*".into());
        headers.insert(
            "User-Agent".into(),
            options
                .user_agent
                .clone()
                .unwrap_or_else(|| DESKTOP_UA.to_string())
                .into(),
        );
        headers.insert("Origin".into(), format!("https://{}", options.host).into());
        headers.insert("Referer".into(), referer.into());
        headers
    }
}

/// The page a browser would be on while playing this title.
#[must_use]
pub fn play_referer(host: &str, subject_id: &str, detail_path: &str, kind: &str) -> String {
    let path = detail_path
        .trim_start_matches('/')
        .replace("movies/detail/", "movies/")
        .replace("series/detail/", "series/");
    format!("https://{host}/spa/videoPlayPage/{path}?id={subject_id}&type=/{kind}/detail&detailSe=&detailEp=&lang=en")
}

/// Anything this short with no stated resolution is not the title itself.
const PREVIEW_CLIP_SECONDS: u64 = 60;

/// Identities MovieBox does not trust get a short notice clip in place of
/// the title: no resolution, and far too short to be a film or an episode.
fn is_preview_clip(file: &Value) -> bool {
    let unlabelled = file["resolutions"].as_str().is_none_or(str::is_empty);
    unlabelled
        && file["duration"]
            .as_u64()
            .is_some_and(|seconds| seconds <= PREVIEW_CLIP_SECONDS)
}

/// A title reduced to its letters and digits, for comparing.
fn squash(title: &str) -> String {
    title
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn guest_from(headers: &header::HeaderMap) -> Option<Guest> {
    let header = headers.get("x-user")?.to_str().ok()?.to_string();
    let parsed: Value = serde_json::from_str(&header).ok()?;
    let token = parsed["token"].as_str()?.to_string();
    Some(Guest { header, token })
}

pub fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// The titles in a list payload, whichever of the two keys it used.
fn items(data: &Value) -> Vec<Item> {
    let subjects = if data["items"].is_array() {
        &data["items"]
    } else {
        &data["subjectList"]
    };
    list(subjects).iter().map(Item::from_subject).collect()
}

/// Percent-encode a value for use in a query string.
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}
