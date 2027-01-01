//! KissKH drama listings.

use axum::http::{HeaderMap, StatusCode};
use loco_rs::prelude::*;
use serde_json::json;

use super::moviebox::{number, text, upstream, Params};
use super::streams::present;
use crate::{browser::Chrome, sources::kisskh, views::api};

#[debug_handler]
async fn search(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let Some(query) = text(&params, "q") else {
        return api::fail(StatusCode::BAD_REQUEST, "Query required");
    };
    let up = upstream(&ctx).await?;
    match kisskh::search(up.client.http(), &query).await {
        Ok(results) => api::ok(json!({ "results": results })),
        Err(error) => api::upstream(error),
    }
}

#[debug_handler]
async fn latest(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let up = upstream(&ctx).await?;
    match kisskh::latest(up.client.http(), number(&params, "page").unwrap_or(1)).await {
        Ok(page) => api::ok(page),
        Err(error) => api::upstream(error),
    }
}

/// Episode streams. KissKH only gives these to its own player, so the
/// player page is opened in a browser and its traffic is read. With
/// browsers switched off the answer is an honest empty list.
async fn streams(
    ctx: &AppContext,
    headers: &HeaderMap,
    show_id: String,
    episode: String,
) -> Result<Response> {
    let chrome = Chrome::from_context(ctx)?;
    let number = episode.parse::<u32>().unwrap_or(1).max(1);
    if !chrome.enabled() || !show_id.chars().all(|c| c.is_ascii_digit()) {
        return api::ok(json!({
            "showId": show_id,
            "episode": episode,
            "count": 0,
            "streams": [],
            "message": "KissKH streams are not available on this server yet",
        }));
    }
    let up = upstream(ctx).await?;
    let found = kisskh::episode_streams(up.client.http(), &chrome, &show_id, number).await;
    let streams = present(ctx, &up, headers, found)?;
    api::ok(json!({
        "showId": show_id,
        "episode": episode,
        "count": streams.len(),
        "streams": streams,
    }))
}

#[debug_handler]
async fn first_episode(
    State(ctx): State<AppContext>,
    Path(show_id): Path<String>,
    headers: HeaderMap,
) -> Result<Response> {
    streams(&ctx, &headers, show_id, "1".to_string()).await
}

#[debug_handler]
async fn episode(
    State(ctx): State<AppContext>,
    Path((show_id, episode)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response> {
    streams(&ctx, &headers, show_id, episode).await
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/kdrama")
        .add("/search", get(search))
        .add("/latest", get(latest))
        .add("/streams/{id}", get(first_episode))
        .add("/streams/{id}/{episode}", get(episode))
}
