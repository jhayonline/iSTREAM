//! The MovieBox catalogue and its streams.

use std::{collections::HashMap, sync::Arc, time::Duration};

use axum::http::{HeaderMap, StatusCode};
use futures::future::join_all;
use loco_rs::prelude::*;
use serde_json::{json, Map, Value};

use crate::{
    models::settings,
    sources::{
        moviebox::{Filter, Item, MovieBox, Options},
        tmdb,
    },
    streams::proxy,
    views::api,
};

const HERO_CACHE_KEY: &str = "moviebox:hero";
const HERO_TTL: Duration = Duration::from_secs(600);
const HERO_POOL: usize = 20;
const HERO_SLIDES: usize = 12;
const HERO_TMDB_CANDIDATES: usize = 10;
/// Title fragments of cable shows that crowd out everything else by rating.
const HERO_SKIP: [&str; 5] = ["sistas", "divorced", "202", "all the queen", "tyler perry"];

pub type Params = Query<HashMap<String, String>>;

pub fn number(params: &HashMap<String, String>, key: &str) -> Option<u32> {
    params.get(key).and_then(|value| value.trim().parse().ok())
}

pub fn text(params: &HashMap<String, String>, key: &str) -> Option<String> {
    params.get(key).filter(|value| !value.is_empty()).cloned()
}

pub struct Upstream {
    pub client: Arc<MovieBox>,
    pub options: Options,
    pub config: Map<String, Value>,
}

/// The MovieBox client with the options and settings in force.
///
/// # Errors
/// When settings cannot be read.
pub async fn upstream(ctx: &AppContext) -> Result<Upstream> {
    let config = settings::Model::merged(ctx).await?;
    let setting = |key: &str| {
        config
            .get(key)
            .and_then(Value::as_str)
            .filter(|v| !v.is_empty())
            .map(str::to_string)
    };
    let options = Options {
        host: setting("movieboxHost").unwrap_or_else(|| "moviebox.ph".to_string()),
        user_agent: setting("movieboxUserAgent"),
    };
    Ok(Upstream {
        client: MovieBox::from_context(ctx)?,
        options,
        config,
    })
}

#[debug_handler]
async fn home(State(ctx): State<AppContext>) -> Result<Response> {
    let up = upstream(&ctx).await?;
    match up.client.home(&up.options).await {
        Ok(home) => api::ok(home),
        Err(error) => api::upstream(error),
    }
}

#[debug_handler]
async fn discover(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let up = upstream(&ctx).await?;
    if let Some(channel_id) = number(&params, "channelId") {
        let filter = Filter {
            channel_id,
            ..Filter::default()
        };
        return match up.client.filter(&up.options, &filter).await {
            Ok(page) => api::ok(page),
            Err(error) => api::upstream(error),
        };
    }
    match up.client.discover(&up.options).await {
        Ok(sections) => api::ok(json!({ "sections": sections })),
        Err(error) => api::upstream(error),
    }
}

async fn section_items(ctx: AppContext, title: &str) -> Result<Response> {
    let up = upstream(&ctx).await?;
    match up.client.section(&up.options, title).await {
        Ok(items) => api::ok(json!({ "items": items })),
        Err(error) => api::upstream(error),
    }
}

#[debug_handler]
async fn section(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    match text(&params, "title") {
        Some(title) => section_items(ctx, &title).await,
        None => api::fail(StatusCode::BAD_REQUEST, "title query required"),
    }
}

/// A route that lists one named rail of the home page.
fn rail(title: &'static str) -> axum::routing::MethodRouter<AppContext> {
    get(move |State(ctx): State<AppContext>| async move { section_items(ctx, title).await })
}

#[debug_handler]
async fn trending(State(ctx): State<AppContext>) -> Result<Response> {
    let up = upstream(&ctx).await?;
    match up.client.trending(&up.options, 1).await {
        Ok(items) => api::ok(json!({ "items": items })),
        Err(error) => api::upstream(error),
    }
}

async fn filtered(ctx: AppContext, filter: Filter) -> Result<Response> {
    let up = upstream(&ctx).await?;
    match up.client.filter(&up.options, &filter).await {
        Ok(page) => api::ok(page),
        Err(error) => api::upstream(error),
    }
}

#[debug_handler]
async fn bollywood(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let movies = params.get("type").is_none_or(|kind| kind == "movie");
    let filter = Filter {
        country: Some("India".to_string()),
        channel_id: if movies { 1 } else { 2 },
        page: number(&params, "page").unwrap_or(1),
        ..Filter::default()
    };
    filtered(ctx, filter).await
}

/// Channel 7 is short-form series.
#[debug_handler]
async fn shorts(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let filter = Filter {
        channel_id: 7,
        page: number(&params, "page").unwrap_or(1),
        ..Filter::default()
    };
    filtered(ctx, filter).await
}

#[debug_handler]
async fn filter(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let filter = Filter {
        page: number(&params, "page").unwrap_or(1),
        per_page: number(&params, "perPage").unwrap_or(0),
        channel_id: number(&params, "channelId").unwrap_or(0),
        genre: text(&params, "genre"),
        country: text(&params, "country"),
        year: text(&params, "year"),
        sort: text(&params, "sort"),
    };
    filtered(ctx, filter).await
}

#[debug_handler]
async fn info(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let Some(path) = text(&params, "path") else {
        return api::fail(StatusCode::BAD_REQUEST, "path query required");
    };
    let up = upstream(&ctx).await?;
    match up.client.detail(&up.options, &path).await {
        Ok(data) => api::ok(json!({ "data": data })),
        Err(error) => api::upstream(error),
    }
}

#[debug_handler]
async fn search(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let Some(keyword) = text(&params, "keyword") else {
        return api::fail(StatusCode::BAD_REQUEST, "keyword query required");
    };
    let up = upstream(&ctx).await?;
    let page = number(&params, "page").unwrap_or(1);
    let kind = number(&params, "type").unwrap_or(0);
    match up.client.search(&up.options, &keyword, page, kind).await {
        Ok(page) => api::ok(page),
        Err(error) => api::upstream(error),
    }
}

/// The slides at the top of the home page: well-rated titles from a few
/// rails, each with its description, trailer and stills.
#[debug_handler]
async fn hero(State(ctx): State<AppContext>) -> Result<Response> {
    if let Some(cached) = ctx.cache.get::<Value>(HERO_CACHE_KEY).await? {
        return format::json(cached);
    }
    let up = upstream(&ctx).await?;
    let (client, options) = (&up.client, &up.options);

    let (trending, kdrama, cdrama) = futures::join!(
        client.trending(options, 1),
        client.section(options, "K-Drama"),
        client.section(options, "C-Drama"),
    );
    if let (Err(error), Err(_), Err(_)) = (&trending, &kdrama, &cdrama) {
        return api::upstream(error);
    }

    // Titles popular on TMDB, when a key is configured, looked up on MovieBox.
    let tmdb_titles = popular_on_tmdb(&up).await;
    let tmdb_matches = join_all(tmdb_titles.iter().map(|(title, kind)| async move {
        client
            .search(options, title, 1, *kind)
            .await
            .ok()?
            .items
            .into_iter()
            .next()
    }))
    .await;

    let mut pool: Vec<Item> = Vec::new();
    let candidates = tmdb_matches
        .into_iter()
        .flatten()
        .chain(kdrama.unwrap_or_default())
        .chain(cdrama.unwrap_or_default())
        .chain(trending.unwrap_or_default());
    for item in candidates {
        let title = item.title.as_str().unwrap_or_default().to_lowercase();
        let known = pool.iter().any(|seen| seen.id == item.id);
        if !item.id.is_null() && !known && !HERO_SKIP.iter().any(|word| title.contains(word)) {
            pool.push(item);
        }
    }
    pool.sort_by(|a, b| b.rating_value().total_cmp(&a.rating_value()));
    pool.truncate(HERO_POOL);

    let enriched = join_all(pool.into_iter().map(|mut item| {
        let tmdb_titles = &tmdb_titles;
        async move {
            let path = item.detail_path.as_str()?.to_string();
            let mut detail = client.detail(options, &path).await.ok()??;
            let subject = &mut detail["subject"];
            if subject["description"].as_str().is_none_or(str::is_empty) {
                return None;
            }
            item.description = subject["description"].take();
            item.trailer = Some(subject["trailer"].take());
            item.stills = Some(subject["stills"].take());
            item.subject_type = subject["subjectType"].take();
            item.is_tmdb = Some(
                tmdb_titles
                    .iter()
                    .any(|(title, _)| item.title == title.as_str()),
            );
            Some(item)
        }
    }))
    .await;
    let items: Vec<Item> = enriched.into_iter().flatten().take(HERO_SLIDES).collect();

    let reply = json!({ "success": true, "count": items.len(), "items": items });
    if !items.is_empty() {
        ctx.cache
            .insert_with_expiry(HERO_CACHE_KEY, &reply, HERO_TTL)
            .await?;
    }
    format::json(reply)
}

/// `(title, MovieBox kind)` of TMDB's popular movies and series. Empty when
/// no TMDB key is configured or TMDB is unreachable.
async fn popular_on_tmdb(up: &Upstream) -> Vec<(String, u32)> {
    let Some(key) = up
        .config
        .get("tmdbApiKeys")
        .and_then(|keys| keys[0].as_str())
    else {
        return Vec::new();
    };
    let http = up.client.http();
    let (movies, series) = futures::join!(
        tmdb::popular(http, key, "movie", 1),
        tmdb::popular(http, key, "tv", 1)
    );
    movies
        .unwrap_or_default()
        .iter()
        .chain(series.unwrap_or_default().iter())
        .filter_map(
            |entry| match (entry["title"].as_str(), entry["name"].as_str()) {
                (Some(title), _) => Some((title.to_string(), 1)),
                (None, Some(name)) => Some((name.to_string(), 2)),
                (None, None) => None,
            },
        )
        .take(HERO_TMDB_CANDIDATES)
        .collect()
}

/// Playable sources for a movie, or for one episode of a series.
#[debug_handler]
async fn play(
    State(ctx): State<AppContext>,
    Path((id, path)): Path<(String, String)>,
    Query(params): Params,
    headers: HeaderMap,
) -> Result<Response> {
    let up = upstream(&ctx).await?;
    let (client, options) = (&up.client, &up.options);

    let (season, episode) = match (number(&params, "season"), number(&params, "episode")) {
        (Some(season), Some(episode)) => (season, episode),
        // Not told which episode: a movie has none, a series starts at 1x1.
        (season, episode) => match client.detail(options, &path).await {
            Ok(Some(detail)) if detail["subject"].is_object() => {
                if detail["subject"]["subjectType"] == 1 {
                    (0, 0)
                } else {
                    (
                        season.filter(|n| *n > 0).unwrap_or(1),
                        episode.filter(|n| *n > 0).unwrap_or(1),
                    )
                }
            }
            Ok(_) => return api::fail(StatusCode::NOT_FOUND, "Content not found"),
            Err(error) => return api::upstream(error),
        },
    };

    let mut streams = client
        .stream_list(options, "MovieBox", &id, &path, season, episode)
        .await;
    if streams.is_empty() {
        return api::fail(StatusCode::NOT_FOUND, "Streams not found");
    }
    if proxy::enabled(&up.config) {
        streams = proxy::wrap(&ctx, streams, &proxy::server_url(&up.config, &headers))?;
    }
    api::ok(json!({ "id": id, "path": path, "count": streams.len(), "streams": streams }))
}

pub fn routes() -> Routes {
    Routes::new()
        .prefix("/api/moviebox")
        .add("/home", get(home))
        .add("/discover", get(discover))
        .add("/section", get(section))
        .add("/trending", get(trending))
        .add("/popular-movie", rail("Popular Movie"))
        .add("/popular-series", rail("Popular Series"))
        .add("/hot-shorts", rail("🔥Hot Short TV"))
        .add("/sa", rail("SA Drama"))
        .add("/thai", rail("Thai-Drama"))
        .add("/turkish", rail("Turkish Drama"))
        .add("/western", rail("Western TV"))
        .add("/animation", rail("Animation Collection"))
        .add("/black-shows", rail("Must-watch Black Shows"))
        .add("/hero", get(hero))
        .add("/bollywood", get(bollywood))
        .add("/shorts", get(shorts))
        .add("/filter", get(filter))
        .add("/info", get(info))
        .add("/search", get(search))
        .add("/play/{id}/{*path}", get(play))
}
