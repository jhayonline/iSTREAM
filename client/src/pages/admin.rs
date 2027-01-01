//! Admin panel: server status, configuration overrides and provider toggles.

use crate::api::{self, list, truthy};
use crate::js;
use leptos::ev::KeyboardEvent;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Map, Value};
use wasm_bindgen::JsCast;

const PANELS: &[(&str, &str)] = &[
    ("panel-status", "Server Status"),
    ("panel-core", "Core"),
    ("panel-quality", "Quality / Filters"),
    ("panel-keys", "Keys"),
    ("panel-febbox", "FebBox / PStream"),
    ("panel-advanced", "Advanced"),
    ("panel-live", "Live Config"),
];

const REGIONS: &[(&str, &str)] = &[
    ("", "(auto / none)"),
    ("USA7", "US East"),
    ("USA6", "US West"),
    ("USA5", "US Middle"),
    ("UK3", "United Kingdom"),
    ("CA1", "Canada"),
    ("FR1", "France"),
    ("DE2", "Germany"),
    ("HK1", "Hong Kong"),
    ("IN1", "India"),
    ("AU1", "Australia"),
    ("SZ", "China"),
];

const QUALITY_PRESETS: &[(&str, &str)] = &[
    ("all", "All"),
    ("480p", "480p+"),
    ("720p", "720p+"),
    ("1080p", "1080p+"),
    ("1440p", "1440p+"),
    ("2160p", "4K+"),
    ("custom", "Custom JSON"),
];

const CODEC_PRESETS: &[(&str, &str)] = &[
    ("none", "None"),
    ("all", "All"),
    ("dv", "Dolby Vision (DV)"),
    ("hdr", "HDR / HDR10(+)"),
    ("advanced", "Advanced JSON"),
];

/// TMDB id used to smoke-test each provider.
const CHECK_TMDB_ID: &str = "293660";
const SKIP_RESET_CONFIRM: &str = "ns_confirmReset_skip";

#[derive(Clone, Copy, PartialEq)]
enum Confirm {
    Reset,
    Restart,
}

#[derive(Clone, PartialEq)]
struct ProviderStatus {
    name: String,
    enabled: bool,
    cookie_required: bool,
    cookie_ok: bool,
    /// Result of the functional check: label and badge colour classes.
    functional: (String, &'static str),
    notes: String,
}

const BADGE_OK: &str = "bg-accent/15 text-accent";
const BADGE_OFF: &str = "bg-raised text-dim";
const BADGE_WARN: &str = "bg-warn text-ink";
const BADGE_FAIL: &str = "bg-danger text-fg";

#[derive(Clone, Copy)]
struct Admin {
    panel: RwSignal<String>,
    sidebar_open: RwSignal<bool>,
    loaded: RwSignal<bool>,
    port: RwSignal<String>,
    region: RwSignal<String>,
    defaults: RwSignal<Vec<String>>,
    cookies: RwSignal<Vec<String>>,
    keys: RwSignal<Vec<String>>,
    quality_preset: RwSignal<String>,
    quality_raw: RwSignal<String>,
    codec_preset: RwSignal<String>,
    codec_raw: RwSignal<String>,
    disable_cache: RwSignal<bool>,
    disable_url_validation: RwSignal<bool>,
    disable_4khdhub_validation: RwSignal<bool>,
    enable_proxy: RwSignal<bool>,
    cache_dir: RwSignal<String>,
    merged: RwSignal<Value>,
    overrides: RwSignal<Value>,
    providers: RwSignal<Vec<String>>,
    status: RwSignal<(bool, String)>,
    confirm: RwSignal<Option<Confirm>>,
    metrics: RwSignal<String>,
    endpoints: RwSignal<String>,
    provider_status: RwSignal<Vec<ProviderStatus>>,
    check_summary: RwSignal<String>,
}

/// The config API has used both `{ merged, override }` and `{ config }` envelopes.
fn split_config(data: &Value) -> (Value, Value) {
    let merged = if data["merged"].is_object() { &data["merged"] } else { &data["config"] };
    let merged = if merged.is_object() { merged.clone() } else { json!({}) };
    let overrides =
        if data["override"].is_object() { data["override"].clone() } else { json!({}) };
    (merged, overrides)
}

fn has_config(data: &Value) -> bool {
    data["merged"].is_object() || data["config"].is_object()
}

/// A setting as the form should show it: the override if present, else the merged value.
fn setting<'a>(merged: &'a Value, overrides: &'a Value, key: &str) -> &'a Value {
    if overrides[key].is_null() {
        &merged[key]
    } else {
        &overrides[key]
    }
}

fn as_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn strings(v: &Value) -> Vec<String> {
    list(v).iter().filter_map(|s| s.as_str().map(str::to_string)).filter(|s| !s.is_empty()).collect()
}

fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}

fn provider_flag(name: &str) -> String {
    let mut chars = name.chars();
    let head: String = chars.next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
    format!("enable{head}{}Provider", chars.as_str())
}

fn invalid_json(raw: &str) -> bool {
    let raw = raw.trim();
    (raw.contains('{') || raw.contains('[')) && serde_json::from_str::<Value>(raw).is_err()
}

impl Admin {
    fn new() -> Self {
        Self {
            panel: RwSignal::new("panel-core".into()),
            sidebar_open: RwSignal::new(false),
            loaded: RwSignal::new(false),
            port: RwSignal::new(String::new()),
            region: RwSignal::new(String::new()),
            defaults: RwSignal::new(Vec::new()),
            cookies: RwSignal::new(Vec::new()),
            keys: RwSignal::new(Vec::new()),
            quality_preset: RwSignal::new("all".into()),
            quality_raw: RwSignal::new(String::new()),
            codec_preset: RwSignal::new("none".into()),
            codec_raw: RwSignal::new(String::new()),
            disable_cache: RwSignal::new(false),
            disable_url_validation: RwSignal::new(false),
            disable_4khdhub_validation: RwSignal::new(false),
            enable_proxy: RwSignal::new(false),
            cache_dir: RwSignal::new(String::new()),
            merged: RwSignal::new(json!({})),
            overrides: RwSignal::new(json!({})),
            providers: RwSignal::new(Vec::new()),
            status: RwSignal::new((false, String::new())),
            confirm: RwSignal::new(None),
            metrics: RwSignal::new("loading...".into()),
            endpoints: RwSignal::new("loading...".into()),
            provider_status: RwSignal::new(Vec::new()),
            check_summary: RwSignal::new(String::new()),
        }
    }

    fn say(self, message: impl Into<String>) {
        self.status.set((false, message.into()));
    }

    fn fail(self, message: impl Into<String>) {
        self.status.set((true, message.into()));
    }

    fn show(self, panel: &str) {
        self.panel.set(panel.to_string());
        self.sidebar_open.set(false);
        if let Ok(history) = window().history() {
            let _ = history.replace_state_with_url(
                &wasm_bindgen::JsValue::NULL,
                "",
                Some(&format!("#{panel}")),
            );
        }
        if panel == "panel-status" {
            self.load_status();
        }
    }

    /// Copy a config payload into the form.
    fn fill(self, data: &Value) {
        let (merged, overrides) = split_config(data);
        let value = |key: &str| setting(&merged, &overrides, key);

        self.port.set(as_text(value("port")));
        self.region.set(as_text(value("defaultRegion")));
        self.defaults.set(strings(value("defaultProviders")));

        let cookies = value("febboxCookies");
        self.cookies.set(match cookies {
            Value::String(raw) => {
                let raw = raw.trim();
                serde_json::from_str::<Vec<String>>(raw).unwrap_or_else(|_| {
                    raw.split(['\n', ';', ','])
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
            }
            other => strings(other),
        });

        let keys = value("tmdbApiKeys");
        self.keys.set(if keys.is_array() {
            strings(keys)
        } else {
            value("tmdbApiKey").as_str().map(|k| vec![k.to_string()]).unwrap_or_default()
        });

        let quality = as_text(value("minQualitiesRaw"));
        let preset = quality.to_lowercase();
        if QUALITY_PRESETS.iter().any(|(id, _)| *id == preset && *id != "custom") {
            self.quality_preset.set(preset);
            self.quality_raw.set(String::new());
        } else if quality.is_empty() {
            self.quality_preset.set("all".into());
            self.quality_raw.set(String::new());
        } else {
            self.quality_preset.set("custom".into());
            self.quality_raw.set(quality);
        }

        let codecs = as_text(value("excludeCodecsRaw"));
        let mode = match serde_json::from_str::<Value>(&codecs) {
            Ok(parsed) if parsed.is_object() => {
                match (parsed["excludeDV"] == true, parsed["excludeHDR"] == true) {
                    (false, false) => "none",
                    (true, true) => "all",
                    (true, false) => "dv",
                    (false, true) => "hdr",
                }
            }
            _ if codecs.is_empty() => "none",
            _ => "advanced",
        };
        self.codec_preset.set(mode.into());
        self.codec_raw.set(if mode == "advanced" { codecs } else { String::new() });

        self.disable_cache.set(truthy(value("disableCache")));
        self.disable_url_validation.set(truthy(value("disableUrlValidation")));
        self.disable_4khdhub_validation.set(truthy(value("disable4khdhubUrlValidation")));
        self.enable_proxy.set(truthy(value("enableProxy")));
        self.cache_dir.set(as_text(value("showboxCacheDir")));

        self.merged.set(merged);
        self.overrides.set(overrides);
        self.loaded.set(true);
    }

    fn reload(self) {
        spawn_local(async move {
            match api::get("/api/config").await {
                Ok(reply) if reply.ok => {
                    self.fill(&reply.json.unwrap_or_default());
                    self.say("");
                }
                Ok(_) => self.fail("Load failed: Failed to fetch config"),
                Err(error) => self.fail(format!("Load failed: {error}")),
            }
            // Older servers have no provider listing; the status report names them too.
            for url in ["/api/providers", "/api/status"] {
                let names: Vec<String> = match api::get(url).await {
                    Ok(reply) if reply.ok => list(&reply.json.unwrap_or_default()["providers"])
                        .iter()
                        .filter_map(|p| p["name"].as_str().map(str::to_string))
                        .collect(),
                    _ => Vec::new(),
                };
                if !names.is_empty() {
                    self.providers.set(names);
                    break;
                }
            }
        });
    }

    fn errors(self) -> Vec<&'static str> {
        let mut errors = Vec::new();
        if self.quality_preset.get() == "custom" && invalid_json(&self.quality_raw.get()) {
            errors.push("Min Qualities invalid JSON");
        }
        if self.codec_preset.get() == "advanced" && invalid_json(&self.codec_raw.get()) {
            errors.push("Exclude Codecs invalid JSON");
        }
        let port = self.port.get();
        let port = port.trim();
        if !port.is_empty() && !port.parse::<u32>().is_ok_and(|p| (1..=65535).contains(&p)) {
            errors.push("Port must be 1-65535");
        }
        let allowed = |c: char| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | ',' | '-')
        };
        if self.defaults.get().iter().any(|name| !name.chars().all(allowed)) {
            errors.push("Default Providers contains invalid chars");
        }
        errors
    }

    fn payload(self) -> Value {
        let optional = |s: String| {
            let s = s.trim().to_string();
            if s.is_empty() { Value::Null } else { Value::String(s) }
        };
        let mut payload = Map::new();
        let defaults = self.defaults.get_untracked();
        if !defaults.is_empty() {
            payload.insert("defaultProviders".into(), json!(defaults));
        }
        payload.insert("port".into(), optional(self.port.get_untracked()));
        payload.insert(
            "minQualitiesRaw".into(),
            match self.quality_preset.get_untracked().as_str() {
                "custom" => optional(self.quality_raw.get_untracked()),
                preset => json!(preset),
            },
        );
        let exclude = |dv: bool, hdr: bool| {
            Value::String(json!({ "excludeDV": dv, "excludeHDR": hdr }).to_string())
        };
        payload.insert(
            "excludeCodecsRaw".into(),
            match self.codec_preset.get_untracked().as_str() {
                "all" => exclude(true, true),
                "dv" => exclude(true, false),
                "hdr" => exclude(false, true),
                "advanced" => optional(self.codec_raw.get_untracked()),
                _ => exclude(false, false),
            },
        );
        payload.insert("defaultRegion".into(), optional(self.region.get_untracked()));
        payload.insert("febboxCookies".into(), json!(self.cookies.get_untracked()));
        payload.insert("enableProxy".into(), json!(self.enable_proxy.get_untracked()));
        payload.insert("disableCache".into(), json!(self.disable_cache.get_untracked()));
        payload.insert(
            "disableUrlValidation".into(),
            json!(self.disable_url_validation.get_untracked()),
        );
        payload.insert(
            "disable4khdhubUrlValidation".into(),
            json!(self.disable_4khdhub_validation.get_untracked()),
        );
        payload.insert("showboxCacheDir".into(), optional(self.cache_dir.get_untracked()));
        payload.insert("tmdbApiKeys".into(), json!(self.keys.get_untracked()));
        payload.insert("tmdbApiKey".into(), Value::Null);
        Value::Object(payload)
    }

    /// POST a config patch, then refresh the form from the server's view.
    async fn apply(self, patch: &Value, failure: &str) -> Result<(), String> {
        let reply = api::post("/api/config", Some(patch)).await?;
        let body = reply.json.unwrap_or_default();
        if body["success"] != true {
            return Err(body["error"].as_str().unwrap_or(failure).to_string());
        }
        if has_config(&body) {
            self.fill(&body);
        } else if let Ok(fresh) = api::get_json("/api/config").await {
            self.fill(&fresh);
        }
        Ok(())
    }

    fn save(self) {
        let payload = self.payload();
        spawn_local(async move {
            match self.apply(&payload, "Save failed").await {
                Ok(()) => self.say("Saved ✔"),
                Err(error) => self.fail(error),
            }
        });
    }

    fn request_reset(self) {
        if js::storage_get(SKIP_RESET_CONFIRM).as_deref() == Some("1") {
            self.reset();
        } else {
            self.confirm.set(Some(Confirm::Reset));
        }
    }

    /// Restore every setting to the application defaults.
    fn reset(self) {
        // Arrays are sent empty and flags explicitly so nothing falls back to an
        // environment value.
        let payload = json!({
            "port": null,
            "defaultRegion": null,
            "defaultProviders": [],
            "minQualitiesRaw": "all",
            "excludeCodecsRaw": json!({ "excludeDV": false, "excludeHDR": false }).to_string(),
            "febboxCookies": [],
            "tmdbApiKeys": [],
            "tmdbApiKey": null,
            "enableShowboxProvider": true,
            "enable4khdhubProvider": true,
            "enableMoviesmodProvider": true,
            "enableMp4hydraProvider": true,
            "enableVidzeeProvider": true,
            "enableVixsrcProvider": true,
            "enableProxy": false,
            "disableCache": false,
            "enablePStreamApi": true,
            "disableUrlValidation": false,
            "disable4khdhubUrlValidation": false,
            "showboxCacheDir": null,
        });
        spawn_local(async move {
            match self.apply(&payload, "Clear failed").await {
                Ok(()) => self.say("All settings reset to defaults"),
                Err(error) => self.fail(error),
            }
        });
    }

    fn restart(self) {
        self.say("Restarting server…");
        spawn_local(async move {
            match api::post("/api/restart", None).await {
                Ok(reply) if reply.ok => {}
                Ok(reply) => {
                    let detail =
                        if reply.text.is_empty() { format!("HTTP {}", reply.status) } else { reply.text };
                    return self.fail(format!("Restart failed: {detail}"));
                }
                Err(error) => return self.fail(format!("Restart failed: {error}")),
            }
            // The server exits shortly after replying; wait for it to come back.
            for _ in 0..60 {
                gloo_timers::future::TimeoutFuture::new(1000).await;
                if api::get("/api/health").await.is_ok_and(|r| r.ok) {
                    let _ = window().location().reload();
                    return;
                }
            }
            self.fail("Restart timed out");
        });
    }

    fn logout(self) {
        spawn_local(async move {
            let _ = api::post("/auth/logout", None).await;
            js::replace_location("/login?loggedOut=1");
        });
    }

    /// Toggle a provider on or off, or in or out of the default set.
    fn toggle_provider(self, name: String, make_default: bool) {
        spawn_local(async move {
            let Ok(data) = api::get_json("/api/config").await else {
                return self.fail("Provider fetch failed");
            };
            let (merged, _) = split_config(&data);
            let flag = provider_flag(&name);
            let mut defaults = strings(&merged["defaultProviders"]);
            let was_default = defaults.iter().any(|d| d.eq_ignore_ascii_case(&name));
            let mut patch = Map::new();
            if make_default {
                if was_default {
                    defaults.retain(|d| !d.eq_ignore_ascii_case(&name));
                } else {
                    defaults.push(name.clone());
                    patch.insert(flag, json!(true));
                }
                patch.insert("defaultProviders".into(), json!(defaults));
            } else {
                let enabled = merged[&flag] != false;
                patch.insert(flag, json!(!enabled));
                if enabled {
                    defaults.retain(|d| !d.eq_ignore_ascii_case(&name));
                    patch.insert("defaultProviders".into(), json!(defaults));
                }
            }
            if let Err(error) = self.apply(&Value::Object(patch), "Update failed").await {
                self.fail(format!("Update failed: {error}"));
            }
        });
    }

    fn load_status(self) {
        self.metrics.set("Loading...".into());
        self.endpoints.set("Loading...".into());
        spawn_local(async move {
            let data = match api::get("/api/status").await {
                Ok(reply) if reply.ok => reply.json.unwrap_or_default(),
                Ok(_) => return self.status_failed("Status fetch failed"),
                Err(error) => return self.status_failed(&error),
            };
            if data["success"] != true {
                return self.status_failed("Status error");
            }
            self.metrics.set(pretty(&data["metrics"]));
            self.endpoints.set(strings(&data["endpoints"]).join("\n"));
            self.provider_status.set(
                list(&data["providers"])
                    .iter()
                    .map(|p| ProviderStatus {
                        name: as_text(&p["name"]),
                        enabled: truthy(&p["enabled"]),
                        cookie_required: truthy(&p["cookieRequired"]),
                        cookie_ok: truthy(&p["cookieOk"]),
                        functional: ("?".into(), BADGE_OFF),
                        notes: String::new(),
                    })
                    .collect(),
            );
        });
    }

    fn status_failed(self, reason: &str) {
        self.metrics.set(format!("Failed: {reason}"));
        self.endpoints.set("n/a".into());
        self.provider_status.set(Vec::new());
    }

    /// Ask each enabled provider for streams of a known title.
    fn run_checks(self) {
        spawn_local(async move {
            let names: Vec<(String, bool)> = self
                .provider_status
                .get_untracked()
                .iter()
                .map(|p| (p.name.clone(), p.enabled))
                .collect();
            let total = names.len();
            let mut passed = 0;
            self.check_summary.set("Running checks...".into());
            let record = |index: usize, label: &str, tone: &'static str, notes: String| {
                self.provider_status.update(|rows| {
                    if let Some(row) = rows.get_mut(index) {
                        row.functional = (label.to_string(), tone);
                        row.notes = notes;
                    }
                });
            };
            for (index, (name, enabled)) in names.into_iter().enumerate() {
                if !enabled {
                    record(index, "skip", BADGE_OFF, String::new());
                } else {
                    record(index, "…", BADGE_OFF, String::new());
                    let url = format!("/api/streams/{}/movie/{CHECK_TMDB_ID}", js::encode(&name));
                    match api::get(&url).await {
                        Ok(reply) if reply.ok => {
                            let count = reply.json.map(|j| list(&j["streams"]).len()).unwrap_or(0);
                            if count > 0 {
                                passed += 1;
                                record(index, "ok", BADGE_OK, format!("{count} streams"));
                            } else {
                                record(index, "none", BADGE_FAIL, "No streams array".into());
                            }
                        }
                        Ok(reply) => {
                            record(index, "fail", BADGE_FAIL, format!("HTTP {}", reply.status))
                        }
                        Err(error) => record(index, "fail", BADGE_FAIL, error),
                    }
                }
                self.check_summary
                    .set(format!("Progress: {}/{total} (passed: {passed})", index + 1));
            }
            self.check_summary.set(format!("Checks complete: {passed}/{total} passed"));
        });
    }

    /// Send the user back to sign in once the server says the session is gone.
    fn verify_session(self) {
        spawn_local(async move {
            if let Ok(reply) = api::get("/auth/session").await {
                let signed_out = reply.json.is_some_and(|j| j["authenticated"] == false);
                if reply.status == 401 || signed_out {
                    js::replace_location("/login?expired=1");
                }
            }
        });
    }
}

#[component]
pub fn AdminPanel() -> impl IntoView {
    let admin = Admin::new();
    let errors = Memo::new(move |_| admin.errors());

    // The panel to show is carried in the address, e.g. `/config#panel-keys`.
    let panel_in_address = || {
        let hash = window().location().hash().unwrap_or_default();
        let wanted = hash.trim_start_matches('#');
        PANELS.iter().map(|(id, _)| *id).find(|id| *id == wanted)
    };
    admin.reload();
    admin.show(panel_in_address().unwrap_or("panel-core"));
    let address_changed = window_event_listener(leptos::ev::hashchange, move |_| {
        if let Some(panel) = panel_in_address() {
            if admin.panel.get_untracked() != panel {
                admin.show(panel);
            }
        }
    });

    // Re-check the session when the tab comes back into view.
    let visible = window_event_listener_untyped("visibilitychange", move |_| {
        if document().visibility_state() == web_sys::VisibilityState::Visible {
            admin.verify_session();
        }
    });
    let restored = window_event_listener_untyped("pageshow", move |ev| {
        if ev.dyn_ref::<web_sys::PageTransitionEvent>().is_some_and(|e| e.persisted()) {
            admin.verify_session();
        }
    });
    let escape = window_event_listener(leptos::ev::keydown, move |ev| {
        if ev.key() == "Escape" {
            admin.confirm.set(None);
        }
    });
    on_cleanup(move || {
        address_changed.remove();
        visible.remove();
        restored.remove();
        escape.remove();
    });

    let shown = move |id: &'static str| move || admin.panel.get() != id;
    let missing_cookies = move || admin.loaded.get() && admin.merged.with(|m| strings(&m["febboxCookies"]).is_empty());
    let missing_tmdb = move || {
        admin.loaded.get()
            && admin.merged.with(|m| strings(&m["tmdbApiKeys"]).is_empty() && !truthy(&m["tmdbApiKey"]))
            && admin.overrides.with(|o| strings(&o["tmdbApiKeys"]).is_empty() && !truthy(&o["tmdbApiKey"]))
    };

    view! {
        <div class="min-h-screen lg:pl-64">
            <button
                class="btn btn-primary fixed left-3 top-3 z-50 lg:hidden"
                aria-label="Toggle navigation"
                aria-expanded=move || admin.sidebar_open.get().to_string()
                on:click=move |_| admin.sidebar_open.update(|open| *open = !*open)
            >
                "☰"
            </button>
            <div
                class="fixed inset-0 z-30 bg-black/60 lg:hidden"
                class:hidden=move || !admin.sidebar_open.get()
                on:click=move |_| admin.sidebar_open.set(false)
            ></div>

            <aside class=move || {
                if admin.sidebar_open.get() {
                    "fixed inset-y-0 left-0 z-40 flex w-64 translate-x-0 flex-col gap-3 overflow-y-auto border-r border-line bg-panel p-4 pt-16 transition-transform lg:pt-4"
                } else {
                    "fixed inset-y-0 left-0 z-40 flex w-64 -translate-x-full flex-col gap-3 overflow-y-auto border-r border-line bg-panel p-4 pt-16 transition-transform lg:translate-x-0 lg:pt-4"
                }
            }>
                <crate::layout::Logo />
                <p class="text-xs text-dim">"Admin"</p>
                <nav class="flex flex-col gap-1">
                    <button class="btn btn-danger justify-start" on:click=move |_| admin.logout()>
                        "Logout"
                    </button>
                    <button
                        class="btn btn-danger justify-start"
                        on:click=move |_| admin.confirm.set(Some(Confirm::Restart))
                    >
                        "Restart Server"
                    </button>
                    <div class="my-3 h-px bg-line/60" role="separator"></div>
                    {PANELS
                        .iter()
                        .map(|&(id, label)| {
                            view! {
                                <button
                                    aria-current=move || (admin.panel.get() == id).then_some("page")
                                    class=move || {
                                        if admin.panel.get() == id {
                                            "rounded-xl bg-line px-3 py-2.5 text-left text-sm font-semibold text-fg"
                                        } else {
                                            "rounded-xl px-3 py-2.5 text-left text-sm font-semibold text-dim hover:bg-raised hover:text-fg"
                                        }
                                    }
                                    on:click=move |_| admin.show(id)
                                >
                                    {label}
                                </button>
                            }
                        })
                        .collect_view()}
                </nav>
                <div class="grow"></div>
                <footer class="flex flex-col gap-1 text-center text-xs text-dim">
                    <span>
                        "Admin panel based on TMDB Embed API by "
                        <a class="text-fg underline" href="https://github.com/Inside4ndroid" target="_blank" rel="noopener">
                            "Inside4ndroid"
                        </a>
                    </span>
                    <span>
                        "Credits to "
                        <a class="text-fg underline" href="https://github.com/tapframe/NuvioStreamsAddon" target="_blank" rel="noopener">
                            "NuvioStreamsAddon"
                        </a>
                    </span>
                </footer>
            </aside>

            <main class="mx-auto flex min-h-screen max-w-5xl flex-col">
                <div class="flex flex-col gap-3 px-5 pt-16 lg:px-9 lg:pt-5">
                    <div class="notice notice-warn" class:hidden=move || !missing_cookies()>
                        "No FEBBOX_COOKIES configured. Showbox / PStream streams may be unavailable."
                    </div>
                    <div class="notice notice-info" class:hidden=move || !admin.disable_cache.get()>
                        "Cache is " <strong>"DISABLED"</strong>
                        "; expect slower responses & higher source load."
                    </div>
                    <div class="notice notice-warn" class:hidden=move || !missing_tmdb()>
                        "No TMDB API Keys configured. Metadata-dependent providers may degrade."
                    </div>
                </div>

                <div class="grow px-5 pb-10 pt-6 lg:px-9">
                    <section class="max-w-3xl" class:hidden=shown("panel-status")>
                        <div class="mb-5 flex flex-wrap items-center gap-4">
                            <h1 class="text-2xl font-bold text-fg">"Server Status"</h1>
                            <button class="btn btn-sm" on:click=move |_| admin.load_status()>
                                "Refresh Status"
                            </button>
                        </div>
                        <div class="flex flex-col gap-6">
                            <div class="rounded-xl border border-line bg-panel p-5">
                                <h2 class="mb-3 font-bold text-fg">"Metrics"</h2>
                                <pre class="pre max-h-64">{move || admin.metrics.get()}</pre>
                            </div>
                            <div class="rounded-xl border border-line bg-panel p-5">
                                <h2 class="mb-3 font-bold text-fg">"Providers"</h2>
                                <div class="mb-4 flex flex-wrap items-center gap-3">
                                    <button class="btn btn-sm" on:click=move |_| admin.run_checks()>
                                        "Run Provider Functional Checks"
                                    </button>
                                    <span class="hint" role="status">
                                        {move || admin.check_summary.get()}
                                    </span>
                                </div>
                                <div class="overflow-x-auto">
                                    <table class="w-full text-left text-xs">
                                        <thead class="bg-line text-fg">
                                            <tr>
                                                <th class="p-2">"Name"</th>
                                                <th class="p-2">"Enabled"</th>
                                                <th class="p-2">"Cookie Req"</th>
                                                <th class="p-2">"Cookie OK"</th>
                                                <th class="p-2">"Functional"</th>
                                                <th class="p-2">"Notes"</th>
                                            </tr>
                                        </thead>
                                        <tbody>
                                            {move || {
                                                admin
                                                    .provider_status
                                                    .get()
                                                    .into_iter()
                                                    .map(provider_status_row)
                                                    .collect_view()
                                            }}
                                        </tbody>
                                    </table>
                                </div>
                            </div>
                            <div class="rounded-xl border border-line bg-panel p-5">
                                <h2 class="mb-3 font-bold text-fg">"Endpoints"</h2>
                                <pre class="pre max-h-64">{move || admin.endpoints.get()}</pre>
                            </div>
                        </div>
                    </section>

                    <section class="flex max-w-3xl flex-col gap-5" class:hidden=shown("panel-core")>
                        <h1 class="text-2xl font-bold text-fg">"Core Settings"</h1>
                        <label class="label">
                            "API Port"
                            <span class="hint">"Leave blank to use the server default."</span>
                            <input
                                class=move || {
                                    if errors.get().contains(&"Port must be 1-65535") {
                                        "input input-invalid"
                                    } else {
                                        "input"
                                    }
                                }
                                type="text"
                                inputmode="numeric"
                                placeholder="8787"
                                prop:value=move || admin.port.get()
                                on:input=move |ev| admin.port.set(event_target_value(&ev))
                            />
                        </label>
                        <label class="label">
                            "Default Region"
                            <span class="hint">"This is best left set to auto/none."</span>
                            <select
                                class="select w-full"
                                prop:value=move || admin.region.get()
                                on:change=move |ev| admin.region.set(event_target_value(&ev))
                            >
                                {REGIONS
                                    .iter()
                                    .map(|&(id, name)| view! { <option value=id>{name}</option> })
                                    .collect_view()}
                            </select>
                        </label>
                        <div class="label">
                            "Providers (Enable + Default)"
                            <span class="hint">
                                "Click the power icon to enable or disable a provider, and the star to mark it as a default. Changes apply immediately. If no defaults are selected, all enabled providers aggregate."
                            </span>
                            <div class="flex flex-wrap gap-2" aria-live="polite">
                                {move || {
                                    let merged = admin.merged.get();
                                    let defaults: Vec<String> = strings(&merged["defaultProviders"])
                                        .iter()
                                        .map(|d| d.to_lowercase())
                                        .collect();
                                    admin
                                        .providers
                                        .get()
                                        .into_iter()
                                        .map(|name| {
                                            let enabled = merged[provider_flag(&name)] != false;
                                            let is_default = defaults.contains(&name.to_lowercase());
                                            provider_toggle(admin, name, enabled, is_default)
                                        })
                                        .collect_view()
                                }}
                            </div>
                        </div>
                    </section>

                    <section class="flex max-w-3xl flex-col gap-6" class:hidden=shown("panel-quality")>
                        <h1 class="text-2xl font-bold text-fg">"Quality & Filtering"</h1>
                        <fieldset class="flex flex-col gap-2">
                            <legend class="label">"Minimum Quality"</legend>
                            <p class="hint">
                                "Presets are saved as a simple string. Custom uses the JSON field."
                            </p>
                            <div class="flex flex-wrap gap-2">
                                {radio_group("qualityPreset", QUALITY_PRESETS, admin.quality_preset)}
                            </div>
                            <textarea
                                class=move || {
                                    if errors.get().contains(&"Min Qualities invalid JSON") {
                                        "input input-invalid min-h-24 text-xs"
                                    } else {
                                        "input min-h-24 text-xs"
                                    }
                                }
                                aria-label="Minimum quality JSON"
                                placeholder=r#"{"default":"900p"}"#
                                disabled=move || admin.quality_preset.get() != "custom"
                                prop:value=move || admin.quality_raw.get()
                                on:input=move |ev| admin.quality_raw.set(event_target_value(&ev))
                            ></textarea>
                        </fieldset>
                        <fieldset class="flex flex-col gap-2">
                            <legend class="label">"Exclude Codecs"</legend>
                            <p class="hint">
                                "Presets are saved as JSON. Advanced lets you edit the JSON directly."
                            </p>
                            <div class="flex flex-wrap gap-2">
                                {radio_group("codecPreset", CODEC_PRESETS, admin.codec_preset)}
                            </div>
                            <textarea
                                class=move || {
                                    if errors.get().contains(&"Exclude Codecs invalid JSON") {
                                        "input input-invalid min-h-24 text-xs"
                                    } else {
                                        "input min-h-24 text-xs"
                                    }
                                }
                                aria-label="Excluded codecs JSON"
                                placeholder=r#"{"excludeDV":true,"excludeHDR":false}"#
                                disabled=move || admin.codec_preset.get() != "advanced"
                                prop:value=move || admin.codec_raw.get()
                                on:input=move |ev| admin.codec_raw.set(event_target_value(&ev))
                            ></textarea>
                        </fieldset>
                    </section>

                    <section class="flex max-w-3xl flex-col gap-5" class:hidden=shown("panel-keys")>
                        <h1 class="text-2xl font-bold text-fg">"API Keys"</h1>
                        <TokenList
                            label="TMDB API Keys"
                            hint="Add multiple TMDB API keys. They rotate randomly per request to spread usage."
                            placeholder="Enter TMDB key"
                            add_label="Add Key"
                            empty="No TMDB keys"
                            items=admin.keys
                        />
                    </section>

                    <section class="flex max-w-3xl flex-col gap-5" class:hidden=shown("panel-febbox")>
                        <h1 class="text-2xl font-bold text-fg">"FebBox / PStream"</h1>
                        <p class="hint">
                            "ShowBox fetches content from a cloud storage provider called FebBox. Each FebBox user gets 100GB/month of fast streaming before speeds are reduced."
                        </p>
                        <a class="text-sm text-accent underline" href="https://febbox.com" target="_blank" rel="noopener">
                            "Febbox Website"
                        </a>
                        <TokenList
                            label="FebBox Cookies"
                            hint="Add multiple FebBox ui tokens. They rotate between requests. Removals take effect after saving."
                            placeholder="Enter ui token (without ui=)"
                            add_label="Add Cookie"
                            empty="No cookies added"
                            items=admin.cookies
                        />
                        <h2 class="font-bold text-fg">"How to find your cookie"</h2>
                        <ol class="ml-5 flex list-decimal flex-col gap-3 text-sm text-dim">
                            <li><strong class="text-fg">"Open Febbox.com"</strong>" — go to https://febbox.com in your web browser."</li>
                            <li><strong class="text-fg">"Log in with Google"</strong>" — for safety, use a fresh account."</li>
                            <li><strong class="text-fg">"Open Developer Tools"</strong>" — press F12, or right-click the page and choose Inspect."</li>
                            <li><strong class="text-fg">"Navigate to Cookies"</strong>" — in the Application tab, expand Storage and click Cookies."</li>
                            <li><strong class="text-fg">"Find the \"ui\" cookie"</strong>" — look for the cookie named ui."</li>
                            <li><strong class="text-fg">"Copy the value"</strong>" — paste it above, then click Add Cookie."</li>
                        </ol>
                    </section>

                    <section class="flex max-w-3xl flex-col gap-5" class:hidden=shown("panel-advanced")>
                        <h1 class="text-2xl font-bold text-fg">"Advanced & Providers"</h1>
                        <p class="hint">
                            "These settings change how the API behaves and will affect response times."
                        </p>
                        <div class="flex flex-wrap gap-3">
                            {flag_toggle("Disable Cache", admin.disable_cache)}
                            {flag_toggle("Disable URL Validation", admin.disable_url_validation)}
                            {flag_toggle("Disable 4KHDHub Validation", admin.disable_4khdhub_validation)}
                            {flag_toggle("Enable Stream Proxy", admin.enable_proxy)}
                        </div>
                        <h2 class="text-xl font-bold text-fg">"Paths"</h2>
                        <label class="label">
                            "Showbox Cache Dir"
                            <input
                                class="input"
                                type="text"
                                placeholder="/data/showbox-cache"
                                prop:value=move || admin.cache_dir.get()
                                on:input=move |ev| admin.cache_dir.set(event_target_value(&ev))
                            />
                        </label>
                    </section>

                    <section class="flex max-w-3xl flex-col gap-4" class:hidden=shown("panel-live")>
                        <h1 class="text-2xl font-bold text-fg">"Live Configuration"</h1>
                        <h2 class="font-bold text-fg">"Merged"</h2>
                        <p class="hint">
                            "The currently active configuration, including all merged settings from every source."
                        </p>
                        <pre class="pre max-h-96">
                            {move || {
                                if admin.loaded.get() {
                                    admin.merged.with(pretty)
                                } else {
                                    "loading...".to_string()
                                }
                            }}
                        </pre>
                        <h2 class="font-bold text-fg">"Overrides (user-config.json)"</h2>
                        <p class="hint">
                            "Settings saved from this panel that override the default configuration."
                        </p>
                        <pre class="pre max-h-96">
                            {move || {
                                admin
                                    .overrides
                                    .with(|o| {
                                        if o.as_object().is_some_and(|m| !m.is_empty()) {
                                            pretty(o)
                                        } else {
                                            "(none)".to_string()
                                        }
                                    })
                            }}
                        </pre>
                    </section>
                </div>

                <div class="sticky bottom-0 flex flex-wrap items-center gap-3 border-t border-line bg-panel px-5 py-3 lg:px-9">
                    <button
                        class="btn btn-primary"
                        disabled=move || !admin.loaded.get() || !errors.get().is_empty()
                        on:click=move |_| admin.save()
                    >
                        "Save Overrides"
                    </button>
                    <button class="btn" on:click=move |_| admin.reload()>"Reload"</button>
                    <button class="btn btn-danger-solid" on:click=move |_| admin.request_reset()>
                        "Clear All"
                    </button>
                    <span
                        class=move || {
                            if admin.status.get().0 {
                                "text-xs font-semibold text-danger"
                            } else {
                                "text-xs font-semibold text-fg"
                            }
                        }
                        role="status"
                    >
                        {move || admin.status.get().1}
                    </span>
                    <span class="text-xs font-semibold text-danger" role="alert">
                        {move || {
                            let found = errors.get();
                            (!found.is_empty()).then(|| format!("⚠ {}", found.join(" • ")))
                        }}
                    </span>
                </div>
            </main>

            <ConfirmDialog admin=admin />
        </div>
    }
}

fn provider_status_row(row: ProviderStatus) -> impl IntoView {
    let badge = |label: &'static str, tone: &'static str| {
        view! { <span class=format!("badge min-w-12 {tone}")>{label}</span> }
    };
    view! {
        <tr class="border-t border-line/40">
            <td class="p-2 font-bold text-fg">{row.name}</td>
            <td class="p-2">
                {if row.enabled { badge("on", BADGE_OK) } else { badge("off", BADGE_OFF) }}
            </td>
            <td class="p-2">
                {if row.cookie_required { badge("yes", BADGE_WARN) } else { badge("no", BADGE_OFF) }}
            </td>
            <td class="p-2">
                {if row.cookie_ok { badge("ok", BADGE_OK) } else { badge("missing", BADGE_FAIL) }}
            </td>
            <td class="p-2">
                <span class=format!("badge min-w-12 {}", row.functional.1)>{row.functional.0}</span>
            </td>
            <td class="p-2 text-dim">{row.notes}</td>
        </tr>
    }
}

fn provider_toggle(admin: Admin, name: String, enabled: bool, is_default: bool) -> impl IntoView {
    let (for_enable, for_default) = (name.clone(), name.clone());
    view! {
        <div class=if enabled {
            "flex items-center gap-2 rounded-xl border border-line bg-panel px-2 py-1.5 text-xs text-fg"
        } else {
            "flex items-center gap-2 rounded-xl border border-line bg-panel px-2 py-1.5 text-xs text-dim opacity-60"
        }>
            <button
                type="button"
                class=if enabled {
                    "rounded-xl border border-line bg-raised px-2 py-1 text-accent hover:border-accent"
                } else {
                    "rounded-xl border border-line bg-raised px-2 py-1 text-danger hover:border-accent"
                }
                aria-label=format!("{} {name}", if enabled { "Disable" } else { "Enable" })
                aria-pressed=enabled.to_string()
                on:click=move |_| admin.toggle_provider(for_enable.clone(), false)
            >
                {if enabled { "⏻" } else { "✖" }}
            </button>
            <span class="min-w-16">{name.clone()}</span>
            <button
                type="button"
                class=if is_default {
                    "rounded-xl border border-line bg-raised px-2 py-1 text-warn hover:border-accent"
                } else {
                    "rounded-xl border border-line bg-raised px-2 py-1 text-dim hover:border-accent"
                }
                aria-label=format!("{} {name} as default", if is_default { "Unset" } else { "Set" })
                aria-pressed=is_default.to_string()
                on:click=move |_| admin.toggle_provider(for_default.clone(), true)
            >
                {if is_default { "★" } else { "☆" }}
            </button>
        </div>
    }
}

fn radio_group(
    name: &'static str,
    options: &'static [(&'static str, &'static str)],
    value: RwSignal<String>,
) -> impl IntoView {
    options
        .iter()
        .map(|&(id, label)| {
            view! {
                <label class="flex min-w-28 cursor-pointer items-center justify-center gap-2 rounded-xl border border-line bg-panel px-3 py-2 text-xs hover:border-accent">
                    <input
                        type="radio"
                        class="accent-accent"
                        name=name
                        value=id
                        prop:checked=move || value.get() == id
                        on:change=move |_| value.set(id.to_string())
                    />
                    <span>{label}</span>
                </label>
            }
        })
        .collect_view()
}

fn flag_toggle(label: &'static str, value: RwSignal<bool>) -> impl IntoView {
    view! {
        <label class=move || {
            if value.get() {
                "flex min-h-24 w-44 cursor-pointer flex-col items-center justify-center gap-3 rounded-xl border border-accent bg-line p-4 text-center text-xs font-bold text-fg"
            } else {
                "flex min-h-24 w-44 cursor-pointer flex-col items-center justify-center gap-3 rounded-xl border border-line bg-panel p-4 text-center text-xs font-bold text-fg hover:border-accent"
            }
        }>
            <input
                type="checkbox"
                class="h-4 w-4 accent-accent"
                prop:checked=move || value.get()
                on:change=move |ev| value.set(event_target_checked(&ev))
            />
            <span>{label}</span>
        </label>
    }
}

/// An editable list of secrets (API keys, cookies): add with a field, remove per row.
#[component]
fn TokenList(
    label: &'static str,
    hint: &'static str,
    placeholder: &'static str,
    add_label: &'static str,
    empty: &'static str,
    items: RwSignal<Vec<String>>,
) -> impl IntoView {
    let draft = RwSignal::new(String::new());
    let add = move || {
        let value = draft.get_untracked().trim().to_string();
        if !value.is_empty() {
            items.update(|all| {
                if !all.contains(&value) {
                    all.push(value);
                }
            });
        }
        draft.set(String::new());
    };
    view! {
        <div class="label">
            {label} <span class="hint">{hint}</span>
            <div class="flex gap-2">
                <input
                    class="input"
                    type="text"
                    autocomplete="off"
                    aria-label=label
                    placeholder=placeholder
                    prop:value=move || draft.get()
                    on:input=move |ev| draft.set(event_target_value(&ev))
                    on:keydown=move |ev: KeyboardEvent| {
                        if ev.key() == "Enter" {
                            ev.prevent_default();
                            add();
                        }
                    }
                />
                <button type="button" class="btn shrink-0" on:click=move |_| add()>
                    {add_label}
                </button>
            </div>
            <ul
                class="flex max-h-56 flex-col gap-2 overflow-auto rounded-xl border border-line bg-panel p-3 normal-case"
                aria-live="polite"
            >
                {move || {
                    let all = items.get();
                    if all.is_empty() {
                        return view! { <li class="text-xs italic text-dim">{empty}</li> }.into_any();
                    }
                    all.into_iter()
                        .enumerate()
                        .map(|(index, item)| {
                            view! {
                                <li class="flex items-center justify-between gap-3 rounded-xl border border-line bg-raised px-3 py-2 text-xs">
                                    <code class="break-all text-fg">{item}</code>
                                    <button
                                        type="button"
                                        class="btn btn-sm btn-danger-solid"
                                        aria-label="Remove"
                                        on:click=move |_| {
                                            items
                                                .update(|all| {
                                                    if index < all.len() {
                                                        all.remove(index);
                                                    }
                                                })
                                        }
                                    >
                                        "✕"
                                    </button>
                                </li>
                            }
                        })
                        .collect_view()
                        .into_any()
                }}
            </ul>
        </div>
    }
}

#[component]
fn ConfirmDialog(admin: Admin) -> impl IntoView {
    let dont_ask = RwSignal::new(false);
    let close = move || admin.confirm.set(None);
    let accept = move |kind: Confirm| {
        close();
        match kind {
            Confirm::Reset => {
                if dont_ask.get_untracked() {
                    js::storage_set(SKIP_RESET_CONFIRM, "1");
                }
                admin.reset();
            }
            Confirm::Restart => admin.restart(),
        }
    };
    move || {
        let kind = admin.confirm.get()?;
        let (title, text, points, action): (_, _, &[&str], _) = match kind {
            Confirm::Reset => (
                "Reset All Settings?",
                "This will remove all overrides, delete all TMDB API keys and FebBox cookies, and restore provider and feature flags to their defaults. This action cannot be undone.",
                &[
                    "Clear TMDB keys and FebBox cookies",
                    "Reset provider enable/default selections",
                    "Reapply default quality and validation settings",
                ],
                "Reset Everything",
            ),
            Confirm::Restart => (
                "Restart Server?",
                "This will stop the server process and attempt to restart it. Active requests will be interrupted. Make sure the app is managed by Docker, PM2, systemd, or another supervisor.",
                &[
                    "Interrupts any in-flight API calls",
                    "Server will exit and come back up",
                    "UI will auto-reload when available",
                ],
                "Restart Now",
            ),
        };
        Some(view! {
            <div
                class="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4"
                on:click=move |_| close()
            >
                <div
                    class="w-full max-w-xl rounded-xl border border-line bg-panel p-5"
                    role="dialog"
                    aria-modal="true"
                    aria-labelledby="confirm-title"
                    on:click=|ev| ev.stop_propagation()
                >
                    <h3 id="confirm-title" class="mb-2 text-lg font-bold text-fg">{title}</h3>
                    <p class="mb-3 text-sm text-dim">{text}</p>
                    <ul class="mb-4 ml-5 list-disc text-sm text-dim">
                        {points.iter().map(|p| view! { <li>{*p}</li> }).collect_view()}
                    </ul>
                    {(kind == Confirm::Reset)
                        .then(|| {
                            view! {
                                <label class="mb-4 flex items-center gap-2 text-sm text-dim">
                                    <input
                                        type="checkbox"
                                        class="accent-accent"
                                        prop:checked=move || dont_ask.get()
                                        on:change=move |ev| dont_ask.set(event_target_checked(&ev))
                                    />
                                    "Don't ask again on this device"
                                </label>
                            }
                        })}
                    <div class="flex justify-end gap-3">
                        <button class="btn btn-danger-solid" on:click=move |_| accept(kind)>
                            {action}
                        </button>
                        <button class="btn" on:click=move |_| close()>"Cancel"</button>
                    </div>
                </div>
            </div>
        })
    }
}
