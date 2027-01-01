//! Devices that asked to hear about new releases, and the digest of what is
//! new today.
//!
//! The digest is worked out here; delivering it to phones needs a Firebase
//! project of this server's own, which it does not have, so nothing is sent.

use axum::http::StatusCode;
use loco_rs::prelude::*;
use serde::Deserialize;
use serde_json::{json, Value};

use super::moviebox::{upstream, Params};
use crate::{data::settings::Settings, models::device_tokens, sources::tmdb, views::api};

const LONGEST_TOKEN: usize = 4096;
/// How far down each TMDB list the digest looks.
const LISTED: usize = 6;

#[derive(Deserialize)]
struct Registration {
    fcm_token: Option<String>,
}

#[debug_handler]
async fn register(
    State(ctx): State<AppContext>,
    Json(body): Json<Registration>,
) -> Result<Response> {
    let token = body.fcm_token.as_deref().map(str::trim).unwrap_or_default();
    if token.is_empty() || token.len() > LONGEST_TOKEN {
        return api::fail(StatusCode::BAD_REQUEST, "fcm_token required");
    }
    device_tokens::Model::register(&ctx.db, token).await?;
    api::ok(json!({}))
}

/// Only a scheduler that knows the configured secret may run the digest.
fn allowed(ctx: &AppContext, params: &std::collections::HashMap<String, String>) -> Result<bool> {
    let secret = Settings::from_context(ctx)?.notification_secret;
    Ok(!secret.is_empty() && params.get("secret").is_some_and(|given| *given == secret))
}

fn refused() -> Result<Response> {
    format::render()
        .status(StatusCode::FORBIDDEN)
        .json(json!({ "error": "invalid secret" }))
}

#[debug_handler]
async fn test(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    if !allowed(&ctx, &params)? {
        return refused();
    }
    let devices = device_tokens::Model::count(&ctx.db).await?;
    api::ok(
        json!({ "sent": 0, "tokens": devices, "message": "delivery is not set up on this server" }),
    )
}

/// Films out today and series starting today, per TMDB.
#[debug_handler]
async fn cron(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    if !allowed(&ctx, &params)? {
        return refused();
    }
    let devices = device_tokens::Model::count(&ctx.db).await?;
    let up = upstream(&ctx).await?;
    let today = chrono::Utc::now().format("%Y-%m-%d").to_string();
    let mut items: Vec<Value> = Vec::new();
    if let Some(key) = up
        .config
        .get("tmdbApiKeys")
        .and_then(|keys| keys[0].as_str())
    {
        let http = up.client.http();
        let (films, series) = futures::join!(
            tmdb::now_playing(http, key, 1),
            tmdb::on_the_air(http, key, 1)
        );
        for film in films
            .unwrap_or_default()
            .iter()
            .take(LISTED)
            .filter(|film| film["release_date"] == today.as_str())
        {
            items.push(json!({ "type": "movie", "id": film["id"], "title": film["title"] }));
        }
        for show in series
            .unwrap_or_default()
            .iter()
            .take(LISTED)
            .filter(|show| show["first_air_date"] == today.as_str())
        {
            items.push(json!({ "type": "tv", "id": show["id"], "title": show["name"] }));
        }
    }
    api::ok(json!({
        "sent": 0,
        "tokens": devices,
        "items": items,
        "message": "delivery is not set up on this server",
    }))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/notifications")
        .add("/register", post(register))
        .add("/test", get(test))
        .add("/cron", get(cron))
}
