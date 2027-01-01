//! HTTP helpers plus loose accessors for the API's untyped JSON payloads.

use crate::js;
use serde_json::Value;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{Headers, RequestCredentials, RequestInit, Response};

pub struct Reply {
    pub ok: bool,
    pub status: u16,
    pub json: Option<Value>,
    pub text: String,
}

fn describe(error: JsValue) -> String {
    js::get(&error, "message").as_string().unwrap_or_else(|| "Request failed".into())
}

async fn send(url: &str, init: &RequestInit) -> Result<Reply, String> {
    let window = web_sys::window().ok_or("No window")?;
    let response: Response = JsFuture::from(window.fetch_with_str_and_init(url, init))
        .await
        .map_err(describe)?
        .dyn_into()
        .map_err(describe)?;
    let body = JsFuture::from(response.text().map_err(describe)?).await.map_err(describe)?;
    let text = body.as_string().unwrap_or_default();
    let json = serde_json::from_str(&text).ok();
    Ok(Reply { ok: response.ok(), status: response.status(), json, text })
}

pub async fn get(url: &str) -> Result<Reply, String> {
    send(url, &RequestInit::new()).await
}

/// GET without cookies, for calling a backend on another origin.
pub async fn get_anonymous(url: &str) -> Result<Reply, String> {
    let init = RequestInit::new();
    init.set_credentials(RequestCredentials::Omit);
    send(url, &init).await
}

pub async fn post(url: &str, body: Option<&Value>) -> Result<Reply, String> {
    let init = RequestInit::new();
    init.set_method("POST");
    if let Some(body) = body {
        let headers = Headers::new().map_err(describe)?;
        headers.set("Content-Type", "application/json").map_err(describe)?;
        init.set_headers(&headers);
        init.set_body(&JsValue::from_str(&body.to_string()));
    }
    send(url, &init).await
}

/// GET a URL and parse the body as JSON, whatever the status code.
pub async fn get_json(url: &str) -> Result<Value, String> {
    let reply = get(url).await?;
    reply.json.ok_or_else(|| format!("Unexpected response (HTTP {})", reply.status))
}

/// A JSON value as display text, treating empty strings, zero and null as absent.
pub fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => {
            let f = n.as_f64()?;
            if f == 0.0 {
                None
            } else if f.fract() == 0.0 {
                Some(format!("{}", f as i64))
            } else {
                Some(n.to_string())
            }
        }
        _ => None,
    }
}

/// First present field among `keys`.
pub fn pick(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| text(&v[*k]))
}

pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

pub fn list(v: &Value) -> Vec<Value> {
    v.as_array().cloned().unwrap_or_default()
}

/// The year part of an ISO date such as `2026-03-01`.
pub fn year_of(date: &str) -> String {
    date.split('-').next().unwrap_or_default().to_string()
}

/// True when `url` ends in one of `exts`, ignoring any query string.
pub fn has_ext(url: &str, exts: &[&str]) -> bool {
    let path = url.split('?').next().unwrap_or(url).to_lowercase();
    exts.iter().any(|e| path.ends_with(&format!(".{e}")))
}

pub const VIDEO_EXTS: &[&str] = &["mp4", "mkv", "webm", "ogg", "avi", "mov"];

pub fn is_hls_url(url: &str) -> bool {
    url.contains(".m3u8") || url.contains("m3u8-proxy")
}

/// Append the proxy's download parameters to a stream URL.
pub fn download_url(src: &str, filename: &str) -> String {
    let sep = if src.contains('?') { '&' } else { '?' };
    format!("{src}{sep}download=1&filename={}", crate::js::encode(filename))
}
