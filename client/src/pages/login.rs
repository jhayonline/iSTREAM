//! Admin sign-in, plus the change-password form.

use crate::api;
use crate::js;
use leptos::ev::SubmitEvent;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::json;
use std::time::Duration;

#[derive(Clone, PartialEq)]
enum Tone {
    Neutral,
    Success,
    Error,
}

type Status = RwSignal<(Tone, String)>;

fn status_line(status: Status) -> impl IntoView {
    view! {
        <p
            class=move || match status.get().0 {
                Tone::Neutral => "min-h-5 text-sm text-dim",
                Tone::Success => "min-h-5 text-sm text-accent",
                Tone::Error => "min-h-5 text-sm text-danger",
            }
            role="status"
        >
            {move || status.get().1}
        </p>
    }
}

#[component]
pub fn Login() -> impl IntoView {
    let username = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let status: Status = RwSignal::new((Tone::Neutral, String::new()));
    let locked_until = RwSignal::new(None::<f64>);
    let now = RwSignal::new(js::now_ms());
    let show_password_form = RwSignal::new(false);
    let old_password = RwSignal::new(String::new());
    let new_password = RwSignal::new(String::new());
    let password_status: Status = RwSignal::new((Tone::Neutral, String::new()));

    // Messages carried over from a logout or an expired session.
    let location = window().location();
    let search = location.search().unwrap_or_default();
    if search.contains("loggedOut") {
        status.set((Tone::Success, "Logged out successfully".into()));
    } else if search.contains("expired") {
        status.set((Tone::Error, "Session expired. Please login again.".into()));
    }
    if !search.is_empty() {
        if let (Ok(history), Ok(path)) = (window().history(), location.pathname()) {
            let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&path));
        }
    }

    // Already signed in: go straight to the admin panel.
    spawn_local(async move {
        if let Ok(session) = api::get_json("/auth/session").await {
            if session["authenticated"] == true {
                js::set_location("/config");
            }
        }
    });

    if let Ok(timer) = set_interval_with_handle(
        move || {
            if locked_until.get_untracked().is_some() {
                now.set(js::now_ms());
            }
        },
        Duration::from_secs(1),
    ) {
        on_cleanup(move || timer.clear());
    }
    let countdown = move || {
        let end = locked_until.get()?;
        let seconds = ((end - now.get()) / 1000.0).ceil();
        (seconds > 0.0).then(|| {
            let seconds = seconds as u64;
            format!("{:02}:{:02}", seconds / 60, seconds % 60)
        })
    };

    let sign_in = move |ev: SubmitEvent| {
        ev.prevent_default();
        let user = username.get_untracked().trim().to_string();
        let pass = password.get_untracked();
        if user.is_empty() || pass.is_empty() {
            return;
        }
        status.set((Tone::Neutral, "Authenticating...".into()));
        spawn_local(async move {
            let body = json!({ "username": user, "password": pass });
            let reply = match api::post("/auth/login", Some(&body)).await {
                Ok(reply) => reply.json.unwrap_or_default(),
                Err(_) => {
                    status.set((Tone::Error, "Network error".into()));
                    return;
                }
            };
            if reply["success"] == true {
                status.set((Tone::Success, "Success! Redirecting...".into()));
                gloo_timers::future::TimeoutFuture::new(400).await;
                js::set_location("/config");
                return;
            }
            let message = match reply["error"].as_str().unwrap_or_default() {
                "LOCKED" | "TOO_MANY_ATTEMPTS" => {
                    if let Some(retry) = reply["retryAfter"].as_f64().filter(|s| *s > 0.0) {
                        now.set(js::now_ms());
                        locked_until.set(Some(js::now_ms() + retry * 1000.0));
                    }
                    "Locked due to excessive attempts".to_string()
                }
                "INVALID_CREDENTIALS" => match reply["remaining"].as_i64() {
                    Some(left) => format!("Invalid credentials ({left} attempts left)"),
                    None => "Invalid credentials".to_string(),
                },
                "" => "Login failed".to_string(),
                other => other.to_string(),
            };
            status.set((Tone::Error, message));
        });
    };

    let change_password = move |ev: SubmitEvent| {
        ev.prevent_default();
        let (old, new) = (old_password.get_untracked(), new_password.get_untracked());
        if new.chars().count() < 8 {
            password_status.set((Tone::Error, "Password too short".into()));
            return;
        }
        password_status.set((Tone::Neutral, "Updating...".into()));
        spawn_local(async move {
            let body = json!({ "oldPassword": old, "newPassword": new });
            match api::post("/auth/change-password", Some(&body)).await {
                Ok(reply) if reply.json.as_ref().is_some_and(|j| j["success"] == true) => {
                    password_status.set((Tone::Success, "Password updated".into()));
                    old_password.set(String::new());
                    new_password.set(String::new());
                }
                Ok(reply) => {
                    let error = reply
                        .json
                        .and_then(|j| j["error"].as_str().map(str::to_string))
                        .unwrap_or_else(|| "Update failed".into());
                    password_status.set((Tone::Error, error));
                }
                Err(_) => password_status.set((Tone::Error, "Network error".into())),
            }
        });
    };

    view! {
        <main class="flex min-h-screen items-center justify-center p-6">
            <div class="w-full max-w-sm rounded-xl border border-line bg-panel p-6">
                <crate::layout::Logo />
                <h1 class="mb-6 mt-1 text-sm font-semibold text-dim">
                    "Admin sign in"
                </h1>

                {move || {
                    countdown()
                        .map(|remaining| {
                            view! {
                                <div class="notice notice-warn mb-4" role="alert">
                                    "Too many attempts. Try again in " {remaining}
                                </div>
                            }
                        })
                }}

                <form class="flex flex-col gap-4" on:submit=sign_in>
                    <label class="label">
                        "Username"
                        <input
                            class="input"
                            type="text"
                            autocomplete="username"
                            prop:value=move || username.get()
                            on:input=move |ev| username.set(event_target_value(&ev))
                        />
                    </label>
                    <label class="label">
                        "Password"
                        <input
                            class="input"
                            type="password"
                            autocomplete="current-password"
                            prop:value=move || password.get()
                            on:input=move |ev| password.set(event_target_value(&ev))
                        />
                    </label>
                    <button type="submit" class="btn btn-primary">"Sign in"</button>
                    {status_line(status)}
                </form>

                <button
                    class="mt-4 text-xs text-dim underline hover:text-fg"
                    aria-expanded=move || show_password_form.get().to_string()
                    on:click=move |_| show_password_form.update(|open| *open = !*open)
                >
                    "Change password"
                </button>
                <form
                    class="mt-4 flex flex-col gap-4 border-t border-line pt-4"
                    class:hidden=move || !show_password_form.get()
                    on:submit=change_password
                >
                    <label class="label">
                        "Current password"
                        <input
                            class="input"
                            type="password"
                            autocomplete="current-password"
                            prop:value=move || old_password.get()
                            on:input=move |ev| old_password.set(event_target_value(&ev))
                        />
                    </label>
                    <label class="label">
                        "New password"
                        <span class="hint">"At least 8 characters."</span>
                        <input
                            class="input"
                            type="password"
                            autocomplete="new-password"
                            prop:value=move || new_password.get()
                            on:input=move |ev| new_password.set(event_target_value(&ev))
                        />
                    </label>
                    <button type="submit" class="btn">"Update password"</button>
                    {status_line(password_status)}
                </form>
            </div>
        </main>
    }
}
