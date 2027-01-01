//! M3U8 proxy test player: load a playlist through hls.js and watch what it does.

use crate::hls::{self, Hls};
use crate::js;
use crate::layout::TopBar;
use leptos::ev::KeyboardEvent;
use leptos::html::{Div, Video};
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::cell::RefCell;
use web_sys::HtmlVideoElement;

const PRESETS: &[(&str, &str)] = &[
    ("Track 1a1", "http://localhost:6000/pl_sun/tracks-v1a1/mono.ts.m3u8"),
    ("Track 2a1", "http://localhost:6000/pl_sun/tracks-v2a1/mono.ts.m3u8"),
    ("Track 3a1", "http://localhost:6000/pl_sun/tracks-v3a1/mono.ts.m3u8"),
    ("Sports Proxy 6001", "http://localhost:6001/pl_sun/tracks-v1a1/mono.ts.m3u8"),
    ("Cloudflare Worker", "https://m3u8.testpjmail.workers.dev/pl_sun/tracks-v1a1/mono.ts.m3u8"),
];
const MAX_LOG_LINES: usize = 50;

thread_local! {
    static HLS: RefCell<Option<Hls>> = const { RefCell::new(None) };
}

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Info,
    Good,
    Warn,
    Error,
}

impl Tone {
    fn class(self) -> &'static str {
        match self {
            Tone::Info => "text-info",
            Tone::Good => "text-accent",
            Tone::Warn => "text-warn",
            Tone::Error => "text-danger",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Load {
    Idle,
    Loading,
    Loaded,
}

#[derive(Clone, Copy)]
struct Page {
    url: RwSignal<String>,
    load: RwSignal<Load>,
    muted: RwSignal<bool>,
    stats: RwSignal<(Tone, Vec<String>)>,
    log: RwSignal<Vec<(Tone, String)>>,
    buffered: StoredValue<u32>,
    video: NodeRef<Video>,
}

impl Page {
    fn note(self, tone: Tone, message: impl Into<String>) {
        let time: String = js_sys::Date::new_0().to_locale_time_string("en-US").into();
        let line = format!("[{time}] {}", message.into());
        self.log.update(|lines| {
            lines.push((tone, line));
            let extra = lines.len().saturating_sub(MAX_LOG_LINES);
            lines.drain(..extra);
        });
    }

    fn stat(self, tone: Tone, message: &str) {
        self.stats.set((tone, vec![message.to_string()]));
    }

    fn start(self) {
        let url = self.url.get_untracked().trim().to_string();
        if url.is_empty() {
            return self.note(Tone::Error, "Please enter a URL");
        }
        let Some(video) = self.video.get_untracked() else { return };
        self.note(Tone::Info, format!("Loading stream: {url}"));
        if let Some(previous) = HLS.with(|h| h.borrow_mut().take()) {
            previous.destroy();
            self.note(Tone::Info, "Previous HLS instance destroyed");
        }
        self.buffered.set_value(0);
        self.stat(Tone::Warn, "Loading stream...");
        self.load.set(Load::Loading);

        if Hls::is_supported() {
            self.note(Tone::Good, "HLS.js is supported, creating instance");
            let config = js::obj(&[
                ("debug", false.into()),
                ("enableWorker", true.into()),
                ("lowLatencyMode", true.into()),
                ("backBufferLength", 90.into()),
                ("maxBufferLength", 30.into()),
                ("maxMaxBufferLength", 60.into()),
                ("maxFragLookUpTolerance", 0.25.into()),
                ("liveSyncDurationCount", 3.into()),
                ("liveMaxLatencyDurationCount", f64::INFINITY.into()),
                ("preferManagedMediaSource", true.into()),
            ]);
            let Some(mut player) = Hls::new(config) else {
                self.load.set(Load::Idle);
                return self.note(Tone::Error, "Could not create an HLS.js instance");
            };
            self.subscribe(&mut player, &video);
            player.load_source(&url);
            player.attach_media(&video);
            HLS.with(|h| *h.borrow_mut() = Some(player));
        } else if !video.can_play_type("application/vnd.apple.mpegurl").is_empty() {
            self.note(Tone::Info, "Using native HLS player (Safari/iOS)");
            video.set_src(&url);
            self.stat(Tone::Good, "Using native HLS player");
            self.load.set(Load::Loaded);
        } else {
            self.note(Tone::Error, "HLS not supported in this browser");
            self.stat(Tone::Error, "HLS not supported in this browser");
            self.load.set(Load::Idle);
        }
    }

    fn subscribe(self, player: &mut Hls, video: &HtmlVideoElement) {
        let page = self;
        player.on("MEDIA_ATTACHED", move |_, _| {
            page.note(Tone::Good, "Media attached to HLS instance");
        });

        let media = video.clone();
        player.on("MANIFEST_PARSED", move |_, data| {
            let levels = js::get(&js::get(&data, "levels"), "length").as_f64().unwrap_or(0.0);
            page.note(Tone::Good, format!("Manifest parsed! Found {levels} quality levels"));
            page.stat(Tone::Good, "Stream loaded! Press play to start.");
            page.load.set(Load::Loaded);
            media.set_muted(true);
            page.muted.set(true);
            if let Ok(started) = media.play() {
                spawn_local(async move {
                    if wasm_bindgen_futures::JsFuture::from(started).await.is_ok() {
                        page.note(Tone::Good, "Autoplay started");
                    } else {
                        page.note(Tone::Warn, "Autoplay failed, user interaction required");
                        page.stat(Tone::Warn, "Click play to start streaming");
                    }
                });
            }
        });

        let instance = player.handle();
        player.on("ERROR", move |_, data| {
            let details = js::get(&data, "details").as_string().unwrap_or_default();
            if !hls::is_fatal(&data) {
                return page.note(Tone::Warn, format!("Non-fatal error: {details}"));
            }
            let kind = js::get(&data, "type");
            if kind == hls::error_type("NETWORK_ERROR") {
                page.note(Tone::Error, format!("Network error: {details}"));
                page.stat(Tone::Warn, "Network error, retrying...");
                // Retrying can go on indefinitely, so let another stream be loaded meanwhile.
                page.load.set(Load::Idle);
                let _ = js::call(&instance, "startLoad", &[]);
            } else if kind == hls::error_type("MEDIA_ERROR") {
                page.note(Tone::Error, format!("Media error: {details}"));
                page.stat(Tone::Warn, "Media error, recovering...");
                let _ = js::call(&instance, "recoverMediaError", &[]);
            } else {
                let kind = kind.as_string().unwrap_or_default();
                page.note(Tone::Error, format!("Fatal error: {details} ({kind})"));
                page.stat(Tone::Error, &format!("Fatal error: {details}"));
                page.load.set(Load::Idle);
            }
        });

        let (instance, media) = (player.handle(), video.clone());
        player.on("FRAG_BUFFERED", move |_, _| {
            let count = page.buffered.get_value() + 1;
            page.buffered.set_value(count);
            let latency = js::get(&instance, "latency")
                .as_f64()
                .filter(|seconds| *seconds > 0.0)
                .map(|seconds| format!("{}s", seconds.round()))
                .unwrap_or_else(|| "N/A".into());
            let position = media.current_time();
            let ranges = media.buffered();
            let ahead = match ranges.length() {
                0 => 0.0,
                n => ranges.end(n - 1).map(|end| (end - position).max(0.0)).unwrap_or(0.0),
            };
            let dropped = js::call(&media, "getVideoPlaybackQuality", &[])
                .ok()
                .and_then(|quality| js::get(&quality, "droppedVideoFrames").as_f64())
                .unwrap_or(0.0);
            page.stats.set((
                Tone::Good,
                vec![
                    format!("Segments buffered: {count}"),
                    format!("Live latency: {latency}"),
                    format!("Position: {}s", position.round()),
                    format!("Buffer: {}s", ahead.round()),
                    format!("Dropped frames: {dropped}"),
                ],
            ));
        });

        let instance = player.handle();
        player.on("LEVEL_SWITCHED", move |_, data| {
            let level = js::get(&data, "level").as_f64().unwrap_or(0.0);
            let height = js::get(
                &js_sys::Reflect::get_u32(&js::get(&instance, "levels"), level as u32)
                    .unwrap_or_default(),
                "height",
            )
            .as_f64()
            .unwrap_or(0.0);
            page.note(Tone::Info, format!("Switched to quality level: {level} ({height}p)"));
        });
    }

    fn toggle_mute(self) {
        let Some(video) = self.video.get_untracked() else { return };
        let muted = !video.muted();
        video.set_muted(muted);
        self.muted.set(muted);
        self.note(Tone::Info, if muted { "Audio muted" } else { "Audio unmuted" });
    }

    fn toggle_fullscreen(self) {
        let document = document();
        if document.fullscreen_element().is_some() {
            document.exit_fullscreen();
            self.note(Tone::Info, "Exited fullscreen mode");
        } else if let Some(video) = self.video.get_untracked() {
            match video.request_fullscreen() {
                Ok(()) => self.note(Tone::Info, "Entered fullscreen mode"),
                Err(_) => self.note(Tone::Error, "Failed to enter fullscreen"),
            }
        }
    }
}

#[component]
pub fn ProxyTest() -> impl IntoView {
    let page = Page {
        url: RwSignal::new(PRESETS[0].1.to_string()),
        load: RwSignal::new(Load::Idle),
        muted: RwSignal::new(true),
        stats: RwSignal::new((Tone::Info, vec!["Ready to load stream...".to_string()])),
        log: RwSignal::new(Vec::new()),
        buffered: StoredValue::new(0),
        video: NodeRef::new(),
    };
    page.note(Tone::Info, format!("Player initialized. HLS.js version: {}", Hls::version()));
    on_cleanup(|| {
        if let Some(player) = HLS.with(|h| h.borrow_mut().take()) {
            player.destroy();
        }
    });

    // Keep the newest log line in view.
    let log_box = NodeRef::<Div>::new();
    Effect::new(move |_| {
        page.log.track();
        if let Some(element) = log_box.get() {
            element.set_scroll_top(element.scroll_height());
        }
    });

    view! {
        <div class="min-h-screen">
            <TopBar />
            <main class="mx-auto flex max-w-5xl flex-col gap-4 px-4 pb-16">
                <header>
                    <h1 class="text-2xl font-bold text-fg">"M3U8 Proxy Test Player"</h1>
                    <p class="mt-2 text-sm text-dim">"Test streams from your proxy server."</p>
                </header>
                <div class="flex flex-wrap gap-2">
                    {PRESETS
                        .iter()
                        .map(|&(label, url)| {
                            view! {
                                <button
                                    class="btn btn-sm"
                                    on:click=move |_| {
                                        page.url.set(url.to_string());
                                        page.start();
                                    }
                                >
                                    {label}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
                <div class="flex flex-wrap gap-2">
                    <input
                        class="input min-w-64 flex-1"
                        type="text"
                        aria-label="M3U8 URL"
                        placeholder="Enter M3U8 URL (e.g., http://localhost:6000/pl_sun/tracks-v1a1/mono.ts.m3u8)"
                        prop:value=move || page.url.get()
                        on:input=move |ev| page.url.set(event_target_value(&ev))
                        on:keydown=move |ev: KeyboardEvent| {
                            if ev.key() == "Enter" {
                                page.start();
                            }
                        }
                    />
                    <button
                        class="btn btn-primary"
                        disabled=move || page.load.get() == Load::Loading
                        on:click=move |_| page.start()
                    >
                        {move || match page.load.get() {
                            Load::Idle => "Load Stream",
                            Load::Loading => "Loading...",
                            Load::Loaded => "Reload",
                        }}
                    </button>
                    <button
                        class="btn"
                        aria-pressed=move || page.muted.get().to_string()
                        on:click=move |_| page.toggle_mute()
                    >
                        {move || if page.muted.get() { "Unmute" } else { "Mute" }}
                    </button>
                    <button class="btn" on:click=move |_| page.toggle_fullscreen()>
                        "Fullscreen"
                    </button>
                    <button
                        class="btn"
                        on:click=move |_| page.log.set(vec![(Tone::Info, "Logs cleared".to_string())])
                    >
                        "Clear Logs"
                    </button>
                </div>
                <video
                    node_ref=page.video
                    class="aspect-video w-full rounded-xl border border-line bg-black"
                    controls=true
                    prop:muted=true
                    on:play=move |_| {
                        page.load.set(Load::Loaded);
                        page.note(Tone::Good, "Playback started");
                    }
                    on:pause=move |_| page.note(Tone::Info, "Playback paused")
                    on:ended=move |_| page.note(Tone::Info, "Playback ended")
                    on:waiting=move |_| page.note(Tone::Warn, "Buffering...")
                    on:canplay=move |_| page.note(Tone::Good, "Can play")
                ></video>
                <div
                    class=move || {
                        format!(
                            "rounded-xl border border-line bg-panel p-4 text-sm {}",
                            page.stats.get().0.class(),
                        )
                    }
                    role="status"
                >
                    {move || {
                        page.stats
                            .get()
                            .1
                            .into_iter()
                            .map(|line| view! { <div>{line}</div> })
                            .collect_view()
                    }}
                </div>
                <div
                    node_ref=log_box
                    class="h-64 overflow-y-auto rounded-xl border border-line bg-panel p-4 text-xs"
                    role="log"
                >
                    {move || {
                        page.log
                            .get()
                            .into_iter()
                            .map(|(tone, line)| view! { <div class=tone.class()>{line}</div> })
                            .collect_view()
                    }}
                </div>
            </main>
        </div>
    }
}
