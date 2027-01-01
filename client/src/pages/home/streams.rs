//! The stream picker dialog: looks up playable streams for a title and plays one.

use crate::api::{self, download_url, has_ext, is_hls_url, list, pick, text, VIDEO_EXTS};
use crate::hls::{self, Hls};
use super::picker::{self, Field};
use crate::js::{self, encode};
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::Value;
use std::cell::RefCell;
use web_sys::{ScrollBehavior, ScrollIntoViewOptions};

thread_local! {
    static HLS: RefCell<Option<Hls>> = const { RefCell::new(None) };
}

#[derive(Clone, PartialEq)]
pub struct Notice {
    pub danger: bool,
    pub text: String,
}

impl Notice {
    fn warn(text: &str) -> Self {
        Self { danger: false, text: text.to_string() }
    }
    fn error(text: String) -> Self {
        Self { danger: true, text }
    }
    /// The viewer backed out of choosing an episode: nothing to report.
    fn cancelled() -> Self {
        Self { danger: false, text: String::new() }
    }
    fn is_cancelled(&self) -> bool {
        self.text.is_empty()
    }
}

#[derive(Clone, PartialEq)]
pub struct StreamRow {
    pub heading: String,
    pub badge: String,
    pub subtitle: Option<String>,
    pub error: Option<String>,
    pub play_url: String,
    pub download: Option<String>,
    pub raw_label: &'static str,
}

/// What the user asked to watch.
pub enum Request {
    MovieBox { id: String, path: String, title: String, kind: String, subject_type: String },
    /// A title from a catalogue tab (`hitv`, `tmdb`, `kisskh`, `dramacool`).
    Catalog { source: &'static str, id: String, title: String, kind: String },
    AiSports { id: String, title: String },
    LiveTv { url: String, title: String },
    Trailer { url: String, title: String },
}

#[derive(Clone, Copy)]
pub struct StreamModal {
    pub open: RwSignal<bool>,
    pub title: RwSignal<String>,
    pub loading: RwSignal<bool>,
    pub rows: RwSignal<Vec<StreamRow>>,
    pub notice: RwSignal<Option<Notice>>,
    pub playing: RwSignal<bool>,
    pub video: NodeRef<html::Video>,
    request_id: StoredValue<u32>,
}

impl StreamModal {
    pub fn new() -> Self {
        Self {
            open: RwSignal::new(false),
            title: RwSignal::new(String::new()),
            loading: RwSignal::new(false),
            rows: RwSignal::new(Vec::new()),
            notice: RwSignal::new(None),
            playing: RwSignal::new(false),
            video: NodeRef::new(),
            request_id: StoredValue::new(0),
        }
    }

    pub fn load(self, request: Request) {
        self.stop();
        self.rows.set(Vec::new());
        self.notice.set(None);
        self.open.set(true);
        let id = self.request_id.get_value() + 1;
        self.request_id.set_value(id);

        if let Request::Trailer { url, title } = request {
            self.title.set(title);
            self.loading.set(false);
            self.play(&url);
            return;
        }

        self.title.set("Streams Found".to_string());
        self.loading.set(true);
        spawn_local(async move {
            let result = fetch_rows(request).await;
            if self.request_id.get_value() != id {
                return; // a newer request replaced this one
            }
            match result {
                Ok(rows) => self.rows.set(rows),
                Err(notice) if notice.is_cancelled() => {
                    self.close();
                    return;
                }
                Err(notice) => self.notice.set(Some(notice)),
            }
            self.loading.set(false);
        });
    }

    pub fn play(self, url: &str) {
        let Some(video) = self.video.get_untracked() else { return };
        destroy_hls();
        self.playing.set(true);

        if Hls::is_supported() && is_hls_url(url) {
            let config = js::obj(&[
                ("maxBufferLength", 30.into()),
                ("maxMaxBufferLength", 60.into()),
                ("maxBufferSize", (60.0 * 1000.0 * 1000.0).into()),
                ("enableWorker", true.into()),
                ("lowLatencyMode", true.into()),
                ("backBufferLength", 90.into()),
            ]);
            if let Some(mut player) = Hls::new(config) {
                player.load_source(url);
                player.attach_media(&video);
                let media = video.clone();
                player.on("MANIFEST_PARSED", move |_, _| {
                    let _ = media.play();
                });
                let handle = player.handle();
                player.on("ERROR", move |_, data| {
                    if !hls::is_fatal(&data) {
                        return;
                    }
                    let kind = js::get(&data, "type");
                    let recovery = if kind == hls::error_type("NETWORK_ERROR") {
                        "startLoad"
                    } else if kind == hls::error_type("MEDIA_ERROR") {
                        "recoverMediaError"
                    } else {
                        "destroy"
                    };
                    let _ = js::call(&handle, recovery, &[]);
                });
                HLS.with(|slot| *slot.borrow_mut() = Some(player));
            }
        } else {
            video.set_src(url);
            let _ = video.play();
        }

        let options = ScrollIntoViewOptions::new();
        options.set_behavior(ScrollBehavior::Smooth);
        video.scroll_into_view_with_scroll_into_view_options(&options);
    }

    /// Stop playback and hide the player, leaving the stream list in place.
    pub fn stop(self) {
        destroy_hls();
        if let Some(video) = self.video.get_untracked() {
            let _ = video.pause();
            let _ = video.remove_attribute("src");
            video.load();
        }
        self.playing.set(false);
    }

    pub fn close(self) {
        self.stop();
        self.open.set(false);
    }
}

fn destroy_hls() {
    if let Some(player) = HLS.with(|slot| slot.borrow_mut().take()) {
        player.destroy();
    }
}

async fn fetch(url: &str) -> Result<Value, Notice> {
    api::get_json(url).await.map_err(Notice::error)
}

async fn season_and_episode(title: &str) -> Result<(String, String), Notice> {
    let fields = [Field::Number("Season"), Field::Number("Episode")];
    let mut answer = picker::ask("Pick an episode", title, &fields)
        .await
        .ok_or_else(Notice::cancelled)?
        .into_iter();
    let mut next = || answer.next().unwrap_or_else(|| "1".to_string());
    Ok((next(), next()))
}

async fn episode_only(title: &str) -> Result<String, Notice> {
    let answer = picker::ask("Pick an episode", title, &[Field::Number("Episode")])
        .await
        .ok_or_else(Notice::cancelled)?;
    Ok(answer.into_iter().next().unwrap_or_else(|| "1".to_string()))
}

async fn fetch_rows(request: Request) -> Result<Vec<StreamRow>, Notice> {
    match request {
        Request::MovieBox { id, path, title, kind, subject_type } => {
            let subject: i64 = subject_type.parse().unwrap_or(0);
            let episodic = subject == 7 || subject == 2 || kind == "tv" || path.contains("/series/");
            let (season, episode) = if episodic {
                season_and_episode(&title).await?
            } else {
                ("0".to_string(), "0".to_string())
            };
            let path = if path.starts_with('/') { path } else { format!("/{path}") };
            let data =
                fetch(&format!("/api/moviebox/play/{id}{path}?season={season}&episode={episode}"))
                    .await?;
            catalog_rows(&data["streams"], &title, None)
        }
        Request::Catalog { source, id, title, kind } => {
            let mut vault = None;
            let url = match source {
                "hitv" => {
                    let episode = episode_only(&title).await?;
                    format!("/api/hitv/play/{id}/{episode}?title={}", encode(&title))
                }
                "tmdb" => {
                    let kind = if kind.is_empty() {
                        let answer = picker::ask(
                            "Film or series?",
                            &title,
                            &[Field::Choice("Type", &[("movie", "Film"), ("series", "Series")])],
                        )
                        .await
                        .ok_or_else(Notice::cancelled)?;
                        answer.into_iter().next().unwrap_or_else(|| "movie".to_string())
                    } else {
                        kind
                    };
                    let episodic = kind == "series" || kind == "tv";
                    let mut query = String::new();
                    let mut lookup = VaultLookup {
                        id: id.clone(),
                        episodic,
                        season: String::new(),
                        episode: String::new(),
                    };
                    if episodic {
                        (lookup.season, lookup.episode) = season_and_episode(&title).await?;
                        query = format!("?season={}&episode={}", lookup.season, lookup.episode);
                    }
                    vault = Some(lookup);
                    let segment = if kind == "tv" { "series" } else { kind.as_str() };
                    format!("/api/streams/{segment}/{id}{query}")
                }
                "kisskh" => format!("/api/kdrama/streams/{id}/{}", episode_only(&title).await?),
                "dramacool" => {
                    let episode = episode_only(&title).await?;
                    format!("/api/dramacool/browse/streams/{}/{episode}", dramacool_slug(&id))
                }
                other => {
                    return Err(Notice::error(format!("No stream lookup available for {other}.")))
                }
            };
            let data = fetch(&url).await?;
            // Vault serves direct MP4/MKV files for TMDB titles, which makes a
            // better download than an HLS manifest from whichever provider played.
            let vault_url = match vault {
                Some(lookup) => lookup.resolve().await,
                None => None,
            };
            catalog_rows(&data["streams"], &title, vault_url)
        }
        Request::AiSports { id, title } => {
            let data = fetch(&format!("/api/aisports/play/{id}")).await?;
            if list(&data["streams"]).is_empty() {
                return Err(Notice::warn("No live streams available for this match."));
            }
            catalog_rows(&data["streams"], &title, None)
        }
        Request::LiveTv { url, title } => {
            let data =
                fetch(&format!("/api/livetv/match?url={}&resolve=true", encode(&url))).await?;
            let rows = livetv_rows(&data["streams"], &title);
            if rows.is_empty() {
                return Err(Notice::warn("No live streams available for this match."));
            }
            Ok(rows)
        }
        Request::Trailer { .. } => Ok(Vec::new()),
    }
}

/// Dramacool ids are sometimes full URLs; the API wants just the path slug.
fn dramacool_slug(id: &str) -> String {
    if !id.contains("://") {
        return id.to_string();
    }
    web_sys::Url::new(id)
        .map(|u| u.pathname().trim_matches('/').to_string())
        .unwrap_or_else(|_| id.to_string())
}

fn is_direct(url: &str, stream: &Value) -> bool {
    has_ext(url, VIDEO_EXTS)
        || has_ext(url, &["m3u8"])
        || url.contains("m3u8-proxy")
        || stream["format"] == "mp4"
}

fn catalog_rows(
    streams: &Value,
    title: &str,
    vault_url: Option<String>,
) -> Result<Vec<StreamRow>, Notice> {
    let rows: Vec<StreamRow> = list(streams)
        .iter()
        .filter_map(|s| {
            let url = s["url"].as_str()?.to_string();
            let download = (is_direct(&url, s) || vault_url.is_some()).then(|| {
                let src = vault_url.as_deref().unwrap_or(&url);
                let ext = if vault_url.as_deref().is_some_and(|v| has_ext(v, &["mkv"])) {
                    "mkv"
                } else {
                    "mp4"
                };
                download_url(src, &format!("{title}.{ext}"))
            });
            Some(StreamRow {
                heading: pick(s, &["provider"]).unwrap_or_else(|| "Unknown".into()),
                badge: pick(s, &["quality"]).unwrap_or_else(|| "Auto".into()),
                subtitle: Some(pick(s, &["title"]).unwrap_or_else(|| url.clone())),
                error: None,
                play_url: url,
                download,
                raw_label: "RAW",
            })
        })
        .collect();
    if rows.is_empty() {
        Err(Notice::warn("No streams found for this content."))
    } else {
        Ok(rows)
    }
}

fn livetv_rows(streams: &Value, title: &str) -> Vec<StreamRow> {
    list(streams)
        .iter()
        .enumerate()
        .map(|(index, s)| {
            let url = s["proxyUrl"].as_str().unwrap_or_default().to_string();
            let quality = pick(s, &["quality"]).unwrap_or_else(|| "Auto".into());
            let direct =
                has_ext(&url, VIDEO_EXTS) || has_ext(&url, &["m3u8"]) || url.contains("m3u8-proxy");
            StreamRow {
                heading: format!("Stream {} ({quality})", index + 1),
                badge: pick(s, &["language"]).unwrap_or_else(|| "EN".into()),
                subtitle: None,
                error: text(&s["error"]),
                download: direct.then(|| download_url(&url, &format!("{title}.mp4"))),
                play_url: url,
                raw_label: "LINK",
            }
        })
        .collect()
}

struct VaultLookup {
    id: String,
    episodic: bool,
    season: String,
    episode: String,
}

impl VaultLookup {
    /// A direct file URL for this title, or `None` when Vault does not have it.
    async fn resolve(self) -> Option<String> {
        let kind = if self.episodic { "tv" } else { "movie" };
        let mut url = format!("/api/downloads/{kind}/{}", self.id);
        if self.episodic {
            url.push_str(&format!("?season={}&episode={}", self.season, self.episode));
        }
        let reply = api::get(&url).await.ok()?;
        if !reply.ok {
            return None;
        }
        let streams = list(&reply.json?["streams"]);
        let best = streams
            .iter()
            .find(|s| s["url"].as_str().is_some_and(|u| has_ext(u, &["mp4"])) || s["format"] == "mp4")
            .or(streams.first())?;
        best["url"].as_str().map(str::to_string)
    }
}

#[component]
pub fn StreamDialog(modal: StreamModal) -> impl IntoView {
    let escape = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" && modal.open.get_untracked() {
            modal.close();
        }
    });
    on_cleanup(move || {
        escape.remove();
        destroy_hls();
    });

    view! {
        <div
            class="fixed inset-0 z-50 overflow-y-auto bg-ink/85 p-3 backdrop-blur-sm md:p-6"
            class:hidden=move || !modal.open.get()
            on:click=move |_| modal.close()
        >
            <div
                class="mx-auto w-full max-w-4xl overflow-hidden rounded-2xl border border-line bg-panel shadow-2xl shadow-black/60 md:mt-6"
                role="dialog"
                aria-modal="true"
                aria-labelledby="stream-dialog-title"
                on:click=|ev| ev.stop_propagation()
            >
                <div class="flex items-center justify-between gap-4 px-5 py-4">
                    <h2 id="stream-dialog-title" class="truncate text-xl font-bold tracking-tight text-fg">
                        {move || modal.title.get()}
                    </h2>
                    <button class="icon-btn" aria-label="Close" on:click=move |_| modal.close()>
                        <svg viewBox="0 0 24 24" class="h-5 w-5" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" aria-hidden="true">
                            <path d="M6 6l12 12M18 6L6 18" />
                        </svg>
                    </button>
                </div>
                <div class="bg-black" class:hidden=move || !modal.playing.get()>
                    <video
                        node_ref=modal.video
                        controls=true
                        class="aspect-video max-h-[70vh] w-full bg-black"
                    ></video>
                </div>
                <div
                    class="p-5"
                    class:hidden=move || {
                        !modal.loading.get() && modal.notice.with(Option::is_none)
                            && modal.rows.with(Vec::is_empty)
                    }
                >
                    <div class="my-10 text-center" class:hidden=move || !modal.loading.get()>
                        <span class="spinner" role="status" aria-label="Finding sources"></span>
                        <p class="mt-3 text-sm text-dim">"Finding sources"</p>
                    </div>
                    {move || {
                        modal
                            .notice
                            .get()
                            .map(|notice| {
                                let class = if notice.danger {
                                    "notice notice-danger"
                                } else {
                                    "notice notice-warn"
                                };
                                view! { <div class=class role="alert">{notice.text}</div> }
                            })
                    }}
                    <ul class="flex flex-col gap-2">
                        {move || {
                            modal
                                .rows
                                .get()
                                .into_iter()
                                .map(|row| stream_row(modal, row))
                                .collect_view()
                        }}
                    </ul>
                </div>
            </div>
        </div>
    }
}

fn stream_row(modal: StreamModal, row: StreamRow) -> impl IntoView {
    let play_url = row.play_url.clone();
    let actions = match row.error {
        Some(error) => view! {
            <span class="badge bg-danger/15 text-danger">"Unavailable: " {error}</span>
        }
        .into_any(),
        None => view! {
            <button class="btn btn-sm btn-primary" on:click=move |_| modal.play(&play_url)>
                "Play"
            </button>
            {row
                .download
                .map(|href| {
                    view! {
                        <a class="btn btn-sm" href=href target="_blank" rel="noopener">
                            "Download"
                        </a>
                    }
                })}
            <a
                class="px-2 text-xs font-medium text-dim underline-offset-4 hover:text-fg hover:underline"
                href=row.play_url
                target="_blank"
                rel="noopener"
            >
                {row.raw_label}
            </a>
        }
        .into_any(),
    };
    view! {
        <li class="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-line bg-raised/60 px-4 py-3">
            <div class="min-w-0">
                <div class="flex items-center gap-2">
                    <h3 class="truncate font-sans text-sm font-semibold text-fg">{row.heading}</h3>
                    <span class="badge shrink-0 bg-line text-fg">{row.badge}</span>
                </div>
                {row.subtitle.map(|s| view! { <p class="mt-1 truncate text-xs text-dim">{s}</p> })}
            </div>
            <div class="flex flex-wrap items-center gap-2">{actions}</div>
        </li>
    }
}
