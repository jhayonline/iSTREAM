//! A headless Chrome for the sites that only hand out a stream to a real
//! browser: open a page, press play, and note what the player asks for.
//!
//! Chrome itself is not bundled: the one installed on the machine is used,
//! or the one named by the `chrome_path` setting.

use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use chromiumoxide::{
    browser::{Browser, BrowserConfig},
    cdp::browser_protocol::{
        network::{
            EventRequestWillBeSent, EventResponseReceived, GetResponseBodyParams, RequestId,
        },
        page::NavigateParams,
    },
    Page,
};
use futures::StreamExt;
use loco_rs::prelude::*;
use serde_json::{Map, Value};
use tokio::sync::Semaphore;

/// Browsers open at once; each is a whole Chrome process.
const OPEN_AT_ONCE: usize = 3;
/// How long a lookup waits for a free browser before giving up.
const QUEUE_LIMIT: Duration = Duration::from_secs(50);
const LAUNCH_LIMIT: Duration = Duration::from_secs(20);
const CLOSE_LIMIT: Duration = Duration::from_secs(5);
/// How often the page is nudged and the goal is checked.
const TICK: Duration = Duration::from_secs(1);
pub const DESKTOP_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

#[derive(Debug)]
pub struct BrowserError(pub String);

impl std::fmt::Display for BrowserError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

fn failed(error: impl std::fmt::Display) -> BrowserError {
    BrowserError(error.to_string())
}

/// What ends a visit early.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Goal {
    /// A request the page made that `enough` accepts.
    Request,
    /// The body of a response `bodies` accepts.
    Body,
    /// A non-null result from `script`.
    Script,
}

/// One page to open and what to look for there.
pub struct Visit {
    pub url: String,
    /// Sent as the referer of the first navigation.
    pub referer: Option<String>,
    pub goal: Goal,
    /// Requests worth keeping, by address.
    pub wanted: fn(&str) -> bool,
    /// Which kept request ends the visit.
    pub enough: fn(&str) -> bool,
    /// Responses whose body is worth reading, by address.
    pub bodies: fn(&str) -> bool,
    /// Elements clicked once a second, in the page and every frame in it.
    pub click: &'static [&'static str],
    /// An expression evaluated once a second until it yields something
    /// other than null. Promises are awaited.
    pub script: Option<String>,
    /// The longest the visit may take.
    pub limit: Duration,
    /// How long to keep watching after the goal is met, for subtitles and
    /// alternative sources that follow the first.
    pub linger: Duration,
}

fn nothing(_: &str) -> bool {
    false
}

/// Playlists a player asks for; template addresses such as `{v1}` are not
/// real requests.
#[must_use]
pub fn is_playlist(url: &str) -> bool {
    url.contains(".m3u8") && !url.contains("{v") && !url.contains("{s") && !url.starts_with("blob:")
}

fn is_subtitle(url: &str) -> bool {
    let path = url.split('?').next().unwrap_or_default();
    path.ends_with(".vtt") || path.ends_with(".srt")
}

impl Visit {
    /// A visit that ends at the first playlist the page asks for.
    #[must_use]
    pub fn for_playlist(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            referer: None,
            goal: Goal::Request,
            wanted: is_playlist,
            enough: is_playlist,
            bodies: nothing,
            click: &[],
            script: None,
            limit: Duration::from_secs(30),
            linger: Duration::from_millis(1500),
        }
    }
}

/// A request the page made.
#[derive(Debug, Clone)]
pub struct SeenRequest {
    pub url: String,
    pub headers: Map<String, Value>,
}

impl SeenRequest {
    /// The headers a proxy must repeat for the address to answer: where the
    /// request came from and what browser made it.
    #[must_use]
    pub fn replay_headers(&self, fallback_referer: &str) -> Map<String, Value> {
        let mut headers = Map::new();
        let find = |wanted: &str| {
            self.headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
                .and_then(|(_, value)| value.as_str())
        };
        headers.insert(
            "Referer".into(),
            find("referer").unwrap_or(fallback_referer).into(),
        );
        headers.insert(
            "User-Agent".into(),
            find("user-agent").unwrap_or(DESKTOP_USER_AGENT).into(),
        );
        if let Some(origin) = find("origin") {
            headers.insert("Origin".into(), origin.into());
        }
        headers
    }
}

/// What a visit turned up.
#[derive(Debug, Default)]
pub struct Seen {
    pub requests: Vec<SeenRequest>,
    /// Subtitle files the page asked for.
    pub subtitles: Vec<String>,
    /// `(address, body)` of the responses that were read.
    pub bodies: Vec<(String, String)>,
    pub script: Option<Value>,
}

impl Seen {
    /// Subtitles in the shape streams carry them.
    #[must_use]
    pub fn subtitle_entries(&self) -> Vec<Value> {
        self.subtitles
            .iter()
            .map(|url| serde_json::json!({ "url": url, "lang": "en", "label": "English" }))
            .collect()
    }
}

/// The machine's Chrome, and how many may run at once.
pub struct Chrome {
    enabled: bool,
    executable: Option<PathBuf>,
    slots: Semaphore,
    visits: AtomicU64,
}

impl Chrome {
    /// `executable` empty means "find the installed one".
    #[must_use]
    pub fn new(enabled: bool, executable: &str) -> Self {
        Self {
            enabled,
            executable: (!executable.trim().is_empty()).then(|| PathBuf::from(executable.trim())),
            slots: Semaphore::new(OPEN_AT_ONCE),
            visits: AtomicU64::new(0),
        }
    }

    /// The instance registered at boot.
    ///
    /// # Errors
    /// When the app booted without registering it.
    pub fn from_context(ctx: &AppContext) -> Result<Arc<Self>> {
        ctx.shared_store
            .get::<Arc<Self>>()
            .ok_or_else(|| Error::string("the browser is not registered"))
    }

    /// Whether providers that need a browser may run.
    #[must_use]
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    fn config(
        &self,
        profile: &std::path::Path,
    ) -> std::result::Result<BrowserConfig, BrowserError> {
        let mut builder = BrowserConfig::builder()
            .new_headless_mode()
            .user_data_dir(profile)
            .window_size(1280, 720)
            .launch_timeout(LAUNCH_LIMIT)
            // Players sit in frames from other sites. These let one page see
            // the requests of every frame and reach into them to press play.
            .arg("disable-web-security")
            .arg("disable-site-isolation-trials")
            .arg(("disable-features", "IsolateOrigins,site-per-process"))
            .arg(("autoplay-policy", "no-user-gesture-required"))
            .arg(("disable-blink-features", "AutomationControlled"))
            .arg("mute-audio");
        if let Some(executable) = &self.executable {
            builder = builder.chrome_executable(executable);
        }
        builder.build().map_err(failed)
    }

    /// Open a page in a fresh browser and watch it until the goal is met or
    /// time runs out. The browser and its profile are gone when this returns.
    ///
    /// # Errors
    /// When browsers are switched off, none frees up in time, or Chrome
    /// cannot be started. A visit that simply finds nothing is not an error.
    pub async fn visit(&self, visit: Visit) -> std::result::Result<Seen, BrowserError> {
        if !self.enabled {
            return Err(BrowserError(
                "browser-driven providers are switched off".into(),
            ));
        }
        let _slot = tokio::time::timeout(QUEUE_LIMIT, self.slots.acquire())
            .await
            .map_err(|_| BrowserError("every browser is busy".into()))?
            .map_err(failed)?;

        let number = self.visits.fetch_add(1, Ordering::Relaxed);
        let profile =
            std::env::temp_dir().join(format!("istream-chrome-{}-{number}", std::process::id()));
        let launched = Browser::launch(self.config(&profile)?).await;
        let (mut browser, mut handler) = match launched {
            Ok(launched) => launched,
            Err(error) => {
                let _ = tokio::fs::remove_dir_all(&profile).await;
                return Err(BrowserError(format!("could not start Chrome: {error}")));
            }
        };

        // The connection only moves while its handler is polled, so the
        // handler runs alongside the work instead of on a task of its own.
        let drive = async { while handler.next().await.is_some() {} };
        tokio::pin!(drive);
        let seen = tokio::select! {
            seen = watch(&browser, &visit) => seen,
            () = &mut drive => Err(BrowserError("Chrome closed unexpectedly".into())),
        };
        let closing = tokio::time::timeout(CLOSE_LIMIT, async {
            tokio::select! {
                _ = browser.close() => {},
                () = &mut drive => {},
            }
        });
        if closing.await.is_err() {
            let _ = browser.kill().await;
        }
        let _ = browser.wait().await;
        let _ = tokio::fs::remove_dir_all(&profile).await;
        seen
    }
}

/// Clicks the given selectors, and starts any video, in the page and in
/// every frame below it.
fn nudge(selectors: &[&str]) -> String {
    let selectors = serde_json::to_string(selectors).unwrap_or_else(|_| "[]".into());
    format!(
        "(function (selectors) {{\
           const walk = (doc) => {{\
             if (!doc) return;\
             for (const selector of selectors) {{\
               const found = doc.querySelector(selector);\
               if (found) {{ try {{ found.click(); }} catch (e) {{}} }}\
             }}\
             const video = doc.querySelector('video');\
             if (video && video.paused) {{ try {{ video.muted = true; video.play().catch(() => {{}}); }} catch (e) {{}} }}\
             for (const frame of doc.querySelectorAll('iframe')) {{\
               try {{ walk(frame.contentDocument); }} catch (e) {{}}\
             }}\
           }};\
           walk(document);\
           return true;\
         }})({selectors})"
    )
}

async fn watch(browser: &Browser, visit: &Visit) -> std::result::Result<Seen, BrowserError> {
    let page = browser.new_page("about:blank").await.map_err(failed)?;
    let mut requests = page
        .event_listener::<EventRequestWillBeSent>()
        .await
        .map_err(failed)?;
    let mut responses = page
        .event_listener::<EventResponseReceived>()
        .await
        .map_err(failed)?;

    let mut navigate = NavigateParams::builder().url(visit.url.as_str());
    if let Some(referer) = &visit.referer {
        navigate = navigate.referrer(referer.as_str());
    }
    // `execute` returns once the navigation starts; these pages never
    // finish loading in any sense worth waiting for.
    page.execute(navigate.build().map_err(failed)?)
        .await
        .map_err(failed)?;

    let mut seen = Seen::default();
    let mut unread: Vec<(RequestId, String)> = Vec::new();
    let deadline = Instant::now() + visit.limit;
    let mut met_at: Option<Instant> = None;
    let mut tick = tokio::time::interval(TICK);
    let nudge = nudge(visit.click);

    loop {
        tokio::select! {
            Some(event) = requests.next() => {
                let url = event.request.url.clone();
                if is_subtitle(&url) {
                    if !seen.subtitles.contains(&url) {
                        seen.subtitles.push(url);
                    }
                } else if (visit.wanted)(&url) && !seen.requests.iter().any(|known| known.url == url) {
                    if visit.goal == Goal::Request && (visit.enough)(&url) {
                        met_at.get_or_insert_with(Instant::now);
                    }
                    let headers = event.request.headers.inner().as_object().cloned().unwrap_or_default();
                    seen.requests.push(SeenRequest { url, headers });
                }
            }
            Some(event) = responses.next() => {
                if (visit.bodies)(&event.response.url) {
                    unread.push((event.request_id.clone(), event.response.url.clone()));
                }
            }
            _ = tick.tick() => {
                read_bodies(&page, &mut unread, &mut seen).await;
                if visit.goal == Goal::Body && !seen.bodies.is_empty() {
                    met_at.get_or_insert_with(Instant::now);
                }
                if let (Some(script), None) = (&visit.script, &seen.script) {
                    let result = page.evaluate(script.as_str()).await.ok().and_then(|result| result.into_value::<Value>().ok());
                    if let Some(value) = result.filter(|value| !value.is_null()) {
                        seen.script = Some(value);
                        if visit.goal == Goal::Script {
                            met_at.get_or_insert_with(Instant::now);
                        }
                    }
                }
                let _ = page.evaluate(nudge.as_str()).await;
                let lingered = met_at.is_some_and(|met| met.elapsed() >= visit.linger);
                if lingered || Instant::now() >= deadline {
                    break;
                }
            }
        }
    }
    read_bodies(&page, &mut unread, &mut seen).await;
    Ok(seen)
}

/// Read the responses that have finished arriving; the rest stay queued.
async fn read_bodies(page: &Page, unread: &mut Vec<(RequestId, String)>, seen: &mut Seen) {
    let mut waiting = Vec::new();
    for (id, url) in unread.drain(..) {
        match page.execute(GetResponseBodyParams::new(id.clone())).await {
            Ok(body) if !body.result.base64_encoded => {
                seen.bodies.push((url, body.result.body.clone()))
            }
            Ok(_) => {}
            Err(_) => waiting.push((id, url)),
        }
    }
    *unread = waiting;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_playlists_and_subtitles_from_other_requests() {
        assert!(is_playlist("https://cdn.example/a/master.m3u8?token=1"));
        assert!(!is_playlist("https://cdn.example/{v1}/master.m3u8"));
        assert!(!is_playlist("blob:https://site.example/1.m3u8"));
        assert!(!is_playlist("https://cdn.example/a/seg1.ts"));
        assert!(is_subtitle("https://cdn.example/en.vtt?x=1"));
        assert!(!is_subtitle("https://cdn.example/page?file=en.vtt"));
    }

    #[test]
    fn replays_where_a_request_came_from() {
        let mut headers = Map::new();
        headers.insert("referer".into(), "https://player.example/e/1".into());
        headers.insert("Origin".into(), "https://player.example".into());
        headers.insert("Cookie".into(), "session=secret".into());
        let request = SeenRequest {
            url: "https://cdn.example/a.m3u8".into(),
            headers,
        };
        let replay = request.replay_headers("https://fallback.example/");
        assert_eq!(replay["Referer"], "https://player.example/e/1");
        assert_eq!(replay["Origin"], "https://player.example");
        assert_eq!(replay["User-Agent"], DESKTOP_USER_AGENT);
        assert!(!replay.contains_key("Cookie"));

        let bare = SeenRequest {
            url: String::new(),
            headers: Map::new(),
        };
        assert_eq!(
            bare.replay_headers("https://fallback.example/")["Referer"],
            "https://fallback.example/"
        );
    }

    #[test]
    fn quotes_selectors_into_the_click_script() {
        let script = nudge(&["#play", "a[title=\"x\"]"]);
        assert!(script.contains(r##"["#play","a[title=\"x\"]"]"##));
    }

    #[tokio::test]
    async fn refuses_to_start_when_switched_off() {
        let chrome = Chrome::new(false, "");
        let refused = chrome.visit(Visit::for_playlist("about:blank")).await;
        assert!(refused.is_err_and(|error| error.0.contains("switched off")));
    }

    /// A stand-in player site on this machine: a page with a play button, a
    /// frame with its own button, and an API the frame calls.
    async fn serve(listener: tokio::net::TcpListener) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            tokio::spawn(async move {
                let mut buffer = vec![0_u8; 8192];
                let read = socket.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                let path = request.split_whitespace().nth(1).unwrap_or("/");
                let (kind, body) = match path {
                    "/" => (
                        "text/html",
                        "<title>Stand-in</title><button id=play onclick=\"fetch('/video/master.m3u8');fetch('/subs/en.vtt')\">Play</button><iframe src=/frame></iframe>",
                    ),
                    "/frame" => (
                        "text/html",
                        "<button id=inner onclick=\"fetch('/frame/index.m3u8')\">Play</button><script>fetch('/api/answer')</script>",
                    ),
                    "/api/answer" => ("application/json", r#"{"a":{"url":"https://cdn.example/v.m3u8"}}"#),
                    _ => ("text/plain", "ok"),
                };
                let reply = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            });
        }
    }

    /// Needs Chrome on this machine; talks only to the stand-in site above.
    #[tokio::test]
    #[ignore = "starts the installed Chrome"]
    async fn watches_a_page_press_play_and_ask_for_a_playlist() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let site = format!("http://{}", listener.local_addr().expect("address"));
        let server = tokio::spawn(serve(listener));

        let chrome = Chrome::new(true, "");
        let mut visit = Visit::for_playlist(format!("{site}/"));
        visit.enough = |url| url.contains("/frame/index.m3u8");
        visit.bodies = |url| url.ends_with("/api/answer");
        visit.click = &["#play", "#inner"];
        visit.script = Some("document.title || null".into());
        visit.limit = Duration::from_secs(20);
        let seen = chrome.visit(visit).await.expect("visit");
        server.abort();

        let asked: Vec<&str> = seen
            .requests
            .iter()
            .map(|request| request.url.as_str())
            .collect();
        assert!(
            asked.iter().any(|url| url.ends_with("/video/master.m3u8")),
            "{asked:?}"
        );
        assert!(
            asked.iter().any(|url| url.ends_with("/frame/index.m3u8")),
            "{asked:?}"
        );
        assert!(seen
            .subtitles
            .iter()
            .any(|url| url.ends_with("/subs/en.vtt")));
        assert_eq!(seen.bodies.len(), 1, "{:?}", seen.bodies);
        assert!(seen.bodies[0].1.contains("cdn.example"));
        assert_eq!(seen.script, Some(Value::from("Stand-in")));
        let referer = seen.requests[0].replay_headers("fallback");
        assert!(referer["Referer"]
            .as_str()
            .is_some_and(|from| from.starts_with(&site)));
    }
}
