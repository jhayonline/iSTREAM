//! Diagnostic player: fetch `/api/streams`, decrypt every URL and time each one to
//! its first frame, so it is clear which sources actually play.

use crate::hls::{self, Hls};
use crate::js;
use crate::layout::TopBar;
use futures_channel::oneshot;
use gloo_timers::future::TimeoutFuture;
use leptos::html::Video;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::cell::{Cell, RefCell};
use wasm_bindgen::prelude::*;
use web_sys::{HtmlVideoElement, ScrollIntoViewOptions, ScrollLogicalPosition};

const STORAGE_KEY: &str = "istream-diag";
const DASH_SCRIPT: &str = "https://cdn.dashjs.org/latest/dash.all.min.js";
const FIRST_FRAME_TIMEOUT_MS: u32 = 25_000;

type Outcome = Result<(), String>;

thread_local! {
    static HLS: RefCell<Option<Hls>> = const { RefCell::new(None) };
    static DASH: RefCell<Option<(JsValue, Closure<dyn FnMut(JsValue)>)>> = const { RefCell::new(None) };
    /// The play attempt currently waiting for a first frame.
    static ATTEMPT: RefCell<Option<(u32, oneshot::Sender<Outcome>)>> = const { RefCell::new(None) };
    static NEXT_ATTEMPT: Cell<u32> = const { Cell::new(0) };
}

/// Resolve the current attempt, if there still is one.
fn settle(outcome: Outcome) {
    if let Some((_, done)) = ATTEMPT.with(|a| a.borrow_mut().take()) {
        let _ = done.send(outcome);
    }
}

fn settle_attempt(id: u32, outcome: Outcome) {
    if ATTEMPT.with(|a| a.borrow().as_ref().is_some_and(|(current, _)| *current == id)) {
        settle(outcome);
    }
}

fn teardown(video: Option<&HtmlVideoElement>) {
    if let Some(player) = HLS.with(|h| h.borrow_mut().take()) {
        player.destroy();
    }
    if let Some((player, _)) = DASH.with(|d| d.borrow_mut().take()) {
        let _ = js::call(&player, "reset", &[]);
    }
    if let Some(video) = video {
        let _ = video.remove_attribute("src");
        video.load();
    }
}

fn start_playback(video: &HtmlVideoElement) {
    if let Ok(started) = video.play() {
        // Autoplay may be refused; the verdict comes from the media events instead.
        spawn_local(async move {
            let _ = wasm_bindgen_futures::JsFuture::from(started).await;
        });
    }
}

/// Reverse of the engine's `kkey_encrypt`: `"{hour}:{hex}"`, XORed with
/// SHA-256(`kkey` + hour).
fn kkey_decrypt(token: &str, kkey: &str) -> Option<String> {
    let (hour, hex) = token.split_once(':')?;
    let token_hour: i64 = hour.trim().parse().ok()?;
    if hex.len() % 2 != 0 || !hex.is_ascii() {
        return None;
    }
    let encrypted: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
        .collect::<Result<_, _>>()
        .ok()?;
    let now_hour = (js::now_ms() / 3_600_000.0).floor() as i64;
    [token_hour, now_hour, now_hour - 1].into_iter().find_map(|hour| {
        let key = Sha256::digest(format!("{kkey}{hour}"));
        let plain: Vec<u8> =
            encrypted.iter().enumerate().map(|(i, byte)| byte ^ key[i % key.len()]).collect();
        let text = String::from_utf8_lossy(&plain);
        text.starts_with("http").then(|| text.into_owned())
    })
}

fn host_of(url: &str) -> String {
    web_sys::Url::new(url).map(|u| u.host()).unwrap_or_else(|_| "(invalid url)".into())
}

fn clock() -> String {
    let iso: String = js_sys::Date::new_0().to_iso_string().into();
    iso.get(11..19).unwrap_or_default().to_string()
}

#[derive(Clone, PartialEq)]
struct Stream {
    provider: String,
    quality: String,
    format: String,
    title: String,
    /// The playable URL, or `None` when it could not be decrypted.
    playable: Option<String>,
}

#[derive(Clone, PartialEq)]
enum Verdict {
    Untested,
    Loading,
    Pass(u32),
    Fail(u32, String),
}

#[derive(Clone, Copy)]
struct Page {
    kind: RwSignal<String>,
    tmdb: RwSignal<String>,
    season: RwSignal<String>,
    episode: RwSignal<String>,
    base: RwSignal<String>,
    api_key: RwSignal<String>,
    kkey: RwSignal<String>,
    status: RwSignal<(bool, String)>,
    streams: RwSignal<Vec<Stream>>,
    verdicts: RwSignal<Vec<Verdict>>,
    now_playing: RwSignal<String>,
    log: RwSignal<Vec<String>>,
    busy: RwSignal<bool>,
    video: NodeRef<Video>,
}

impl Page {
    fn new() -> Self {
        let saved: Value = js::storage_get(STORAGE_KEY)
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        // Optional page-level defaults, e.g. injected by a local secrets script.
        let preset = js::global("HUE_SECRETS");
        let field = |key: &str, fallback: &str| {
            let value = saved[key]
                .as_str()
                .map(str::to_string)
                .filter(|s| !s.is_empty())
                .or_else(|| js::get(&preset, key).as_string())
                .unwrap_or_else(|| fallback.to_string());
            RwSignal::new(value)
        };
        Self {
            kind: field("type", "tv"),
            tmdb: field("tmdb", "79744"),
            season: field("season", "1"),
            episode: field("episode", "1"),
            base: field("base", "http://localhost:5150"),
            api_key: field("apiKey", ""),
            kkey: field("kkey", ""),
            status: RwSignal::new((
                false,
                "Enter KKEY + API key (saved locally), then Fetch.".to_string(),
            )),
            streams: RwSignal::new(Vec::new()),
            verdicts: RwSignal::new(Vec::new()),
            now_playing: RwSignal::new("No stream loaded.".into()),
            log: RwSignal::new(Vec::new()),
            busy: RwSignal::new(false),
            video: NodeRef::new(),
        }
    }

    /// Inputs (including the secrets) are kept in this browser's localStorage only.
    fn persist(self) {
        let saved = json!({
            "base": self.base.get_untracked(),
            "apiKey": self.api_key.get_untracked(),
            "kkey": self.kkey.get_untracked(),
            "type": self.kind.get_untracked(),
            "tmdb": self.tmdb.get_untracked(),
            "season": self.season.get_untracked(),
            "episode": self.episode.get_untracked(),
        });
        js::storage_set(STORAGE_KEY, &saved.to_string());
    }

    fn say(self, message: impl Into<String>) {
        self.status.set((false, message.into()));
    }

    fn fail(self, message: impl Into<String>) {
        self.status.set((true, message.into()));
    }

    fn note(self, message: String) {
        self.log.update(|lines| lines.insert(0, format!("{}  {message}", clock())));
    }

    fn set_verdict(self, index: usize, verdict: Verdict) {
        self.verdicts.update(|all| {
            if let Some(slot) = all.get_mut(index) {
                *slot = verdict;
            }
        });
    }

    async fn fetch(self) {
        self.persist();
        let kkey = self.kkey.get_untracked().trim().to_string();
        if kkey.is_empty() {
            return self.fail("KKEY is required to decrypt stream URLs.");
        }
        let base = self.base.get_untracked();
        let base = base.trim().trim_end_matches('/');
        let kind = self.kind.get_untracked();
        let mut url = format!("{base}/api/streams/{kind}/{}", self.tmdb.get_untracked().trim());
        let mut query = Vec::new();
        if kind == "tv" {
            query.push(format!("s={}", self.season.get_untracked().trim()));
            query.push(format!("e={}", self.episode.get_untracked().trim()));
        }
        let api_key = self.api_key.get_untracked();
        if !api_key.trim().is_empty() {
            query.push(format!("api_key={}", js::encode(api_key.trim())));
        }
        if !query.is_empty() {
            url = format!("{url}?{}", query.join("&"));
        }

        self.say("Fetching…");
        let started = js::now_ms();
        let reply = match crate::api::get_anonymous(&url).await {
            Ok(reply) => reply,
            Err(error) => {
                return self.fail(format!(
                    "Fetch failed: {error}\n(CORS or mixed content? Check the backend base is reachable from this page.)"
                ));
            }
        };
        if reply.status == 403 {
            return self
                .fail("403 Forbidden — API key missing/wrong (backend has API_KEY set).");
        }
        if !reply.ok {
            return self.fail(format!("HTTP {} from /api/streams", reply.status));
        }
        let data = reply.json.unwrap_or_default();
        let elapsed = (js::now_ms() - started).round();
        let Some(raw) = data["streams"].as_array() else {
            return self.fail("Response had no streams[] array.");
        };

        let mut undecrypted = 0;
        let streams: Vec<Stream> = raw
            .iter()
            .map(|s| {
                let text = |key: &str| s[key].as_str().unwrap_or_default().to_string();
                let playable = s["url"].as_str().and_then(|url| {
                    if url.contains(':') && !url.starts_with("http") {
                        let plain = kkey_decrypt(url, &kkey);
                        undecrypted += usize::from(plain.is_none());
                        plain
                    } else {
                        Some(url.to_string())
                    }
                });
                Stream {
                    provider: text("provider"),
                    quality: text("quality"),
                    format: text("format"),
                    title: text("title"),
                    playable,
                }
            })
            .collect();

        let timings: Vec<String> = data["provider_timings"]
            .as_array()
            .map(|all| {
                all.iter()
                    .map(|p| {
                        format!(
                            "{}:{}",
                            p["provider"].as_str().unwrap_or("?"),
                            p["streams_found"].as_u64().unwrap_or(0)
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        let decrypt_note = if undecrypted > 0 {
            format!("{undecrypted} failed to decrypt (KKEY mismatch/expired). ")
        } else {
            String::new()
        };
        self.say(format!(
            "Fetched {} stream(s) in {elapsed}ms. {decrypt_note}\nproviders → {}",
            streams.len(),
            timings.join(" ")
        ));
        teardown(self.video.get_untracked().as_ref());
        self.verdicts.set(vec![Verdict::Untested; streams.len()]);
        self.streams.set(streams);
    }

    /// Load one stream and wait for its first frame, an error, or the timeout.
    async fn play(self, index: usize) -> bool {
        let Some(stream) = self.streams.with_untracked(|all| all.get(index).cloned()) else {
            return false;
        };
        let (Some(url), Some(video)) = (stream.playable.clone(), self.video.get_untracked())
        else {
            return false;
        };
        teardown(Some(&video));
        self.set_verdict(index, Verdict::Loading);
        self.now_playing.set(format!(
            "▶ #{index} {} {} ({}) — {url}",
            stream.provider, stream.quality, stream.format
        ));
        self.note(format!(
            "#{index} {}/{} loading {}",
            stream.provider,
            stream.format,
            host_of(&url)
        ));

        let started = js::now_ms();
        let (done, result) = oneshot::channel();
        let attempt = NEXT_ATTEMPT.with(|n| {
            n.set(n.get() + 1);
            n.get()
        });
        // Replacing the previous attempt drops its sender, which ends that wait.
        ATTEMPT.with(|a| *a.borrow_mut() = Some((attempt, done)));
        spawn_local(async move {
            TimeoutFuture::new(FIRST_FRAME_TIMEOUT_MS).await;
            settle_attempt(attempt, Err("timeout 25s (no first frame)".into()));
        });

        let is_hls = stream.format == "hls" || crate::api::is_hls_url(&url);
        let is_dash = stream.format == "dash" || url.contains(".mpd");
        let dash_lib = js::global("dashjs");
        if is_hls && Hls::is_supported() {
            let config = js::obj(&[
                ("maxBufferLength", 10.into()),
                ("manifestLoadingTimeOut", 15_000.into()),
                ("fragLoadingTimeOut", 20_000.into()),
            ]);
            if let Some(mut player) = Hls::new(config) {
                player.on("ERROR", |_, data| {
                    if hls::is_fatal(&data) {
                        let text = |key: &str| js::get(&data, key).as_string().unwrap_or_default();
                        let http = js::get(&js::get(&data, "response"), "code")
                            .as_f64()
                            .map(|code| format!(" http {code}"))
                            .unwrap_or_default();
                        settle(Err(format!("HLS {}/{}{http}", text("type"), text("details"))));
                    }
                });
                player.load_source(&url);
                player.attach_media(&video);
                HLS.with(|h| *h.borrow_mut() = Some(player));
            }
            start_playback(&video);
        } else if is_dash && !dash_lib.is_undefined() {
            let player = js::call(&dash_lib, "MediaPlayer", &[])
                .and_then(|factory| js::call(&factory, "create", &[]));
            if let Ok(player) = player {
                let on_error: Closure<dyn FnMut(JsValue)> = Closure::wrap(Box::new(|event| {
                    let error = js::get(&event, "error");
                    let detail = js::get(&error, "message")
                        .as_string()
                        .or_else(|| js_sys::JSON::stringify(&error).ok().and_then(|s| s.as_string()))
                        .unwrap_or_else(|| "unknown error".into());
                    settle(Err(format!("DASH {detail}")));
                }));
                let _ = js::call(&player, "on", &["error".into(), on_error.as_ref().clone()]);
                let _ = js::call(
                    &player,
                    "initialize",
                    &[video.clone().into(), url.as_str().into(), true.into()],
                );
                DASH.with(|d| *d.borrow_mut() = Some((player, on_error)));
            }
        } else {
            video.set_src(&url);
            start_playback(&video);
        }

        let outcome = result.await.unwrap_or_else(|_| Err("interrupted by another stream".into()));
        let elapsed = (js::now_ms() - started).round() as u32;
        match outcome {
            Ok(()) => {
                self.note(format!("#{index} PASS {elapsed}ms"));
                self.set_verdict(index, Verdict::Pass(elapsed));
                true
            }
            Err(why) => {
                self.note(format!("#{index} FAIL {elapsed}ms {why}"));
                self.set_verdict(index, Verdict::Fail(elapsed, why));
                false
            }
        }
    }

    async fn test_all(self) {
        let playable: Vec<usize> = self.streams.with_untracked(|all| {
            all.iter().enumerate().filter(|(_, s)| s.playable.is_some()).map(|(i, _)| i).collect()
        });
        if self.streams.with_untracked(Vec::is_empty) {
            return self.fail("Fetch streams first.");
        }
        self.busy.set(true);
        let mut passed = 0;
        for &index in &playable {
            if let Some(row) = document().get_element_by_id(&format!("stream-{index}")) {
                let options = ScrollIntoViewOptions::new();
                options.set_block(ScrollLogicalPosition::Nearest);
                row.scroll_into_view_with_scroll_into_view_options(&options);
            }
            passed += u32::from(self.play(index).await);
        }
        teardown(self.video.get_untracked().as_ref());
        self.busy.set(false);
        self.say(format!(
            "Auto-test done: {passed}/{} playable streams reached first frame.",
            playable.len()
        ));
    }
}

/// dash.js is only needed here, so it is loaded on demand rather than in the shell.
fn load_dash() {
    if !js::global("dashjs").is_undefined() {
        return;
    }
    let document = document();
    if let (Ok(script), Some(head)) = (document.create_element("script"), document.head()) {
        let _ = script.set_attribute("src", DASH_SCRIPT);
        let _ = script.set_attribute("async", "");
        let _ = head.append_child(&script);
    }
}

#[component]
pub fn Diagnostics() -> impl IntoView {
    let page = Page::new();
    load_dash();
    on_cleanup(|| {
        ATTEMPT.with(|a| a.borrow_mut().take());
        teardown(None);
    });

    let field = move |label: &'static str,
                      value: RwSignal<String>,
                      kind: &'static str,
                      placeholder: &'static str| {
        view! {
            <label class="label">
                {label}
                <input
                    class="input"
                    type=kind
                    placeholder=placeholder
                    autocomplete="off"
                    prop:value=move || value.get()
                    on:input=move |ev| value.set(event_target_value(&ev))
                    on:change=move |_| page.persist()
                />
            </label>
        }
    };

    view! {
        <div class="min-h-screen">
            <TopBar />
            <main class="mx-auto max-w-6xl px-4 pb-16">
                <header class="mb-6">
                    <h1 class="text-2xl font-bold text-fg">"Diagnostic Player"</h1>
                    <p class="mt-2 max-w-3xl text-sm text-dim">
                        "Fetches " <code class="text-fg">"/api/streams"</code>
                        ", decrypts every stream URL, and plays each one in isolation so you can see which sources are playable and how fast they start."
                    </p>
                </header>
                <div class="grid gap-6 lg:grid-cols-[22rem_1fr]">
                    <section class="flex flex-col gap-4 rounded-xl border border-line bg-panel p-4">
                        <div class="grid grid-cols-2 gap-3">
                            <label class="label">
                                "Type"
                                <select
                                    class="select w-full"
                                    on:change=move |ev| {
                                        page.kind.set(event_target_value(&ev));
                                        page.persist();
                                    }
                                >
                                    <option value="tv" selected=move || page.kind.get() == "tv">
                                        "tv"
                                    </option>
                                    <option value="movie" selected=move || page.kind.get() == "movie">
                                        "movie"
                                    </option>
                                </select>
                            </label>
                            {field("TMDB ID", page.tmdb, "text", "")}
                            {field("Season", page.season, "text", "")}
                            {field("Episode", page.episode, "text", "")}
                        </div>
                        {field("Backend base", page.base, "text", "http://localhost:5150")}
                        {field(
                            "API key (stored in this browser only)",
                            page.api_key,
                            "password",
                            "required if backend has API_KEY set",
                        )}
                        {field(
                            "KKEY (stored in this browser only)",
                            page.kkey,
                            "password",
                            "must match backend KKEY to decrypt URLs",
                        )}
                        <div class="flex flex-wrap gap-2">
                            <button
                                class="btn btn-primary"
                                disabled=move || page.busy.get()
                                on:click=move |_| spawn_local(page.fetch())
                            >
                                "Fetch streams"
                            </button>
                            <button
                                class="btn"
                                disabled=move || page.busy.get()
                                on:click=move |_| spawn_local(page.test_all())
                            >
                                "Auto-test all"
                            </button>
                        </div>
                        <p
                            class=move || {
                                if page.status.get().0 {
                                    "whitespace-pre-wrap text-sm text-danger"
                                } else {
                                    "whitespace-pre-wrap text-sm text-fg"
                                }
                            }
                            role="status"
                        >
                            {move || page.status.get().1}
                        </p>
                        <p class="hint">
                            "The backend allows cross-origin requests, so the base can be any engine this browser can reach."
                        </p>
                        <ul class="flex flex-col gap-2">
                            {move || {
                                page.streams
                                    .get()
                                    .into_iter()
                                    .enumerate()
                                    .map(|(index, stream)| stream_row(page, index, stream))
                                    .collect_view()
                            }}
                        </ul>
                    </section>
                    <section class="self-start rounded-xl border border-line bg-panel p-4 lg:sticky lg:top-4">
                        <video
                            node_ref=page.video
                            class="aspect-video w-full bg-black"
                            controls=true
                            playsinline=true
                            on:canplay=move |_| settle(Ok(()))
                            on:loadeddata=move |_| {
                                if page.video.get_untracked().is_some_and(|v| v.ready_state() >= 2) {
                                    settle(Ok(()));
                                }
                            }
                            on:error=move |_| {
                                // A source being unloaded also fires this, with no error set.
                                let Some(error) = page.video.get_untracked().and_then(|v| v.error())
                                else {
                                    return;
                                };
                                let name = match error.code() {
                                    1 => "MEDIA_ERR_ABORTED".to_string(),
                                    2 => "MEDIA_ERR_NETWORK".to_string(),
                                    3 => "MEDIA_ERR_DECODE".to_string(),
                                    4 => "MEDIA_ERR_SRC_NOT_SUPPORTED".to_string(),
                                    code => format!("code {code}"),
                                };
                                let message = error.message();
                                settle(
                                    Err(
                                        if message.is_empty() {
                                            name
                                        } else {
                                            format!("{name}: {message}")
                                        },
                                    ),
                                );
                            }
                        ></video>
                        <p class="hint mt-3 break-all">{move || page.now_playing.get()}</p>
                        <pre class="mt-3 max-h-72 overflow-auto whitespace-pre-wrap text-xs text-dim">
                            {move || page.log.get().join("\n")}
                        </pre>
                    </section>
                </div>
            </main>
        </div>
    }
}

fn stream_row(page: Page, index: usize, stream: Stream) -> impl IntoView {
    let badge = match stream.format.as_str() {
        "hls" => "badge bg-line text-fg",
        "mp4" => "badge bg-info text-ink",
        "dash" => "badge bg-warn text-ink",
        "iframe" => "badge bg-danger text-fg",
        _ => "badge bg-raised text-dim",
    };
    let or_unknown = |s: &str| if s.is_empty() { "?".to_string() } else { s.to_string() };
    let source = match &stream.playable {
        Some(url) if url.contains("m3u8-proxy") => format!("{} via m3u8-proxy", host_of(url)),
        Some(url) if url.contains("ts-proxy") => format!("{} via ts-proxy", host_of(url)),
        Some(url) => host_of(url),
        None => "(decrypt failed)".to_string(),
    };
    let playable = stream.playable.is_some();
    let verdict = move || page.verdicts.with(|all| all.get(index).cloned()).unwrap_or(Verdict::Untested);
    view! {
        <li id=format!("stream-{index}") class="rounded-xl border border-line bg-raised p-3 text-sm">
            <div class="flex items-center justify-between gap-3">
                <div class="min-w-0">
                    <span class=badge>{or_unknown(&stream.format)}</span>
                    " "
                    <strong class="text-fg">{or_unknown(&stream.provider)}</strong>
                    " · "
                    {or_unknown(&stream.quality)}
                </div>
                <button
                    class="btn btn-sm shrink-0"
                    disabled=move || !playable || page.busy.get()
                    on:click=move |_| {
                        spawn_local(async move {
                            page.play(index).await;
                        })
                    }
                >
                    "Play"
                </button>
            </div>
            <p class="mt-2 break-all text-xs text-dim">{stream.title}</p>
            <p class="break-all text-xs text-dim">{source}</p>
            <p
                class=move || match verdict() {
                    Verdict::Untested | Verdict::Loading => "mt-2 text-xs font-semibold text-dim",
                    Verdict::Pass(_) => "mt-2 text-xs font-semibold text-accent",
                    Verdict::Fail(..) => "mt-2 break-words text-xs font-semibold text-danger",
                }
                role="status"
            >
                {move || match verdict() {
                    Verdict::Untested => "not tested".to_string(),
                    Verdict::Loading => "loading…".to_string(),
                    Verdict::Pass(ms) => format!("PLAYS — first frame in {ms}ms"),
                    Verdict::Fail(ms, why) => format!("FAIL ({ms}ms) — {why}"),
                }}
            </p>
        </li>
    }
}
