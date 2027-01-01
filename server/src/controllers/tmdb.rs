//! TMDB listings for the catalogue's TMDB tab.

use axum::http::StatusCode;
use loco_rs::prelude::*;
use serde_json::{json, Value};

use super::moviebox::{number, text, upstream, Params, Upstream};
use crate::{
    sources::{tmdb, SourceResult},
    views::api,
};

fn api_key(up: &Upstream) -> Option<&str> {
    up.config
        .get("tmdbApiKeys")
        .and_then(|keys| keys[0].as_str())
}

fn missing_key() -> Result<Response> {
    api::fail(
        StatusCode::SERVICE_UNAVAILABLE,
        "TMDB key is not configured",
    )
}

fn listing(results: SourceResult<Vec<Value>>) -> Result<Response> {
    match results {
        Ok(results) => format::json(json!({ "results": results })),
        Err(error) => api::upstream(error),
    }
}

/// `movie` unless the request plainly asks for series.
fn kind(requested: Option<&str>) -> &'static str {
    match requested {
        Some("tv" | "series") => "tv",
        _ => "movie",
    }
}

#[debug_handler]
async fn search(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let Some(query) = text(&params, "q") else {
        return api::fail(StatusCode::BAD_REQUEST, "Query parameter \"q\" is required");
    };
    let up = upstream(&ctx).await?;
    let Some(key) = api_key(&up) else {
        return missing_key();
    };
    match tmdb::search(up.client.http(), key, "multi", &query).await {
        Ok(results) => format::json(results),
        Err(error) => api::upstream(error),
    }
}

#[debug_handler]
async fn trending(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let up = upstream(&ctx).await?;
    let Some(key) = api_key(&up) else {
        return missing_key();
    };
    let kind = match params.get("mediaType").map(String::as_str) {
        Some("movie") => "movie",
        Some("tv") => "tv",
        _ => "all",
    };
    let window = if params
        .get("timeWindow")
        .is_some_and(|window| window == "week")
    {
        "week"
    } else {
        "day"
    };
    listing(
        tmdb::trending(
            up.client.http(),
            key,
            kind,
            window,
            number(&params, "page").unwrap_or(1),
        )
        .await,
    )
}

#[debug_handler]
async fn now_playing(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let up = upstream(&ctx).await?;
    let Some(key) = api_key(&up) else {
        return missing_key();
    };
    listing(tmdb::now_playing(up.client.http(), key, number(&params, "page").unwrap_or(1)).await)
}

async fn popular_of(ctx: &AppContext, kind: &str, page: u32) -> Result<Response> {
    let up = upstream(ctx).await?;
    let Some(key) = api_key(&up) else {
        return missing_key();
    };
    listing(tmdb::popular(up.client.http(), key, kind, page).await)
}

/// `/popular?type=movie|tv`, the form the web client uses.
#[debug_handler]
async fn popular(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    popular_of(
        &ctx,
        kind(params.get("type").map(String::as_str)),
        number(&params, "page").unwrap_or(1),
    )
    .await
}

#[debug_handler]
async fn popular_movies(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    popular_of(&ctx, "movie", number(&params, "page").unwrap_or(1)).await
}

#[debug_handler]
async fn popular_series(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    popular_of(&ctx, "tv", number(&params, "page").unwrap_or(1)).await
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/tmdb")
        .add("/search", get(search))
        .add("/trending", get(trending))
        .add("/popular", get(popular))
        .add("/movie/now-playing", get(now_playing))
        .add("/movie/popular", get(popular_movies))
        .add("/tv/popular", get(popular_series))
}
