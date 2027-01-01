//! Streams found for a title are kept for a few hours, so asking again does
//! not go back to every provider.

use std::time::Duration;

use loco_rs::prelude::*;
use serde_json::Value;

const TTL: Duration = Duration::from_secs(4 * 60 * 60);

fn key(kind: &str, id: &str, season: u32, episode: u32) -> String {
    format!("streams:{kind}:{id}:{season}:{episode}")
}

/// # Errors
/// When the cache cannot be read.
pub async fn get(
    ctx: &AppContext,
    kind: &str,
    id: &str,
    season: u32,
    episode: u32,
) -> Result<Vec<Value>> {
    Ok(ctx
        .cache
        .get::<Vec<Value>>(&key(kind, id, season, episode))
        .await?
        .unwrap_or_default())
}

/// Add streams to what is already cached for the title; a stream with a URL
/// seen before replaces the older entry.
///
/// # Errors
/// When the cache cannot be read or written.
pub async fn add(
    ctx: &AppContext,
    kind: &str,
    id: &str,
    season: u32,
    episode: u32,
    found: &[Value],
) -> Result<()> {
    let mut streams = get(ctx, kind, id, season, episode).await?;
    for stream in found {
        if stream["url"].as_str().is_none() {
            continue;
        }
        match streams
            .iter_mut()
            .find(|known| known["url"] == stream["url"])
        {
            Some(known) => *known = stream.clone(),
            None => streams.push(stream.clone()),
        }
    }
    ctx.cache
        .insert_with_expiry(&key(kind, id, season, episode), &streams, TTL)
        .await?;
    Ok(())
}
