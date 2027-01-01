//! HiTV: Asian drama listings by country, genre and sort order. It is a
//! sister site of MovieBox and shares its API, so the same client serves both.

use std::time::Duration;

use axum::http::{HeaderMap, StatusCode};
use futures::future::join_all;
use loco_rs::prelude::*;
use regex::Regex;
use serde_json::{json, Value};

use super::moviebox::{number, text, upstream, Params, Upstream};
use crate::{
    sources::{moviebox::list, tmdb},
    streams::{cache, proxy},
    views::api,
    workers::hitv_library::{self, Worker as LibraryWorker, WorkerArgs as LibraryArgs},
};

const COUNTRIES: [&str; 32] = [
    "All",
    "United States",
    "United Kingdom",
    "Korea",
    "Japan",
    "Bangladesh",
    "China",
    "Egypt",
    "France",
    "Germany",
    "India",
    "Indonesia",
    "Iraq",
    "Italy",
    "Ivory Coast",
    "Kenya",
    "Lebanon",
    "Mexico",
    "Morocco",
    "Nigeria",
    "Pakistan",
    "Philippines",
    "Russia",
    "Saudi Arabia",
    "South Africa",
    "Spain",
    "Syria",
    "Thailand",
    "Malaysia",
    "Turkey",
    "Vietnam",
    "Others",
];
/// Category name and the channel it maps to upstream.
pub const CATEGORIES: [(&str, u32); 4] = [("Drama", 2), ("Movie", 1), ("Variety", 3), ("Anime", 4)];
const GENRES: [&str; 30] = [
    "All",
    "Action",
    "Adventure",
    "Animation",
    "Biography",
    "Comedy",
    "Crime",
    "Documentary",
    "Drama",
    "Family",
    "Fantasy",
    "Film-Noir",
    "Game-Show",
    "History",
    "Horror",
    "Music",
    "Musical",
    "Mystery",
    "News",
    "Reality-TV",
    "Romance",
    "Sci-Fi",
    "Short",
    "Sport",
    "Talk-Show",
    "Thriller",
    "War",
    "Western",
    "Wuxia",
    "Xianxia",
];
const SORTS: [&str; 6] = [
    "ForYou",
    "Hottest",
    "Newest",
    "Latest",
    "Recommend",
    "General",
];

/// The upstream API refuses larger pages.
const MAX_PAGE_SIZE: u32 = 50;

const HERO_CACHE_KEY: &str = "hitv:hero";
const HERO_TTL: Duration = Duration::from_secs(3600);
const HERO_SLIDES: usize = 10;
const HERO_CANDIDATES: usize = 12;
const WEB_PAGE_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64)";

/// What to list.
#[derive(Debug, Clone)]
pub struct Browse {
    pub page: u32,
    pub page_size: u32,
    pub country: String,
    pub category: String,
    pub genre: String,
    pub sort: String,
    pub year: Option<String>,
}

impl Browse {
    fn from_params(
        params: &std::collections::HashMap<String, String>,
        page_size: u32,
        sort: &str,
    ) -> Self {
        Self {
            page: number(params, "page").unwrap_or(1),
            page_size: number(params, "pageSize").unwrap_or(page_size),
            country: text(params, "country").unwrap_or_else(|| "Korea".to_string()),
            category: text(params, "category").unwrap_or_else(|| "Drama".to_string()),
            genre: text(params, "genre").unwrap_or_else(|| "All".to_string()),
            sort: text(params, "sort").unwrap_or_else(|| sort.to_string()),
            year: text(params, "year"),
        }
    }
}

fn list_item(subject: &Value) -> Value {
    let year = subject["releaseDate"]
        .as_str()
        .and_then(|date| date.split('-').next())
        .filter(|year| !year.is_empty());
    json!({
        "id": subject["subjectId"],
        "title": subject["title"],
        "cover": subject["cover"]["url"],
        "rating": subject["imdbRatingValue"],
        "releaseDate": subject["releaseDate"],
        "genre": subject["genre"],
        "year": year,
    })
}

/// One page of a listing: `{ page, hasNext, items }`.
///
/// # Errors
/// When the upstream API cannot be reached or refuses the request.
pub async fn browse(up: &Upstream, browse: &Browse) -> crate::sources::SourceResult<Value> {
    let channel = CATEGORIES
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(&browse.category))
        .map_or(CATEGORIES[0].1, |(_, channel)| *channel);
    let mut body = json!({
        "page": browse.page.max(1),
        "perPage": browse.page_size.clamp(1, MAX_PAGE_SIZE),
        "channelId": channel,
        "sort": browse.sort,
    });
    if !browse.country.is_empty() && browse.country != "All" {
        body["country"] = browse.country.as_str().into();
    }
    if !browse.genre.eq_ignore_ascii_case("all") {
        body["genre"] = browse.genre.as_str().into();
    }
    if let Some(year) = &browse.year {
        body["year"] = year.as_str().into();
    }
    let data = up.client.filter_with(&up.options, &body).await?;
    Ok(json!({
        "page": data["pager"]["page"],
        "hasNext": data["pager"]["hasMore"],
        "items": list(&data["items"]).iter().map(list_item).collect::<Vec<_>>(),
    }))
}

async fn listing(ctx: &AppContext, wanted: Browse) -> Result<Response> {
    let up = upstream(ctx).await?;
    match browse(&up, &wanted).await {
        Ok(page) => api::ok(page),
        Err(error) => api::upstream(error),
    }
}

#[debug_handler]
async fn browse_any(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    listing(&ctx, Browse::from_params(&params, 28, "Hottest")).await
}

/// A drama listing with a fixed sort order.
fn dramas(sort: &'static str) -> axum::routing::MethodRouter<AppContext> {
    get(
        move |State(ctx): State<AppContext>, Query(params): Params| async move {
            let mut wanted = Browse::from_params(&params, 28, sort);
            wanted.category = "Drama".to_string();
            wanted.sort = sort.to_string();
            listing(&ctx, wanted).await
        },
    )
}

#[debug_handler]
async fn drama(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let mut wanted = Browse::from_params(&params, 500, "Hottest");
    wanted.category = "Drama".to_string();
    listing(&ctx, wanted).await
}

/// `/{country}`, `/{country}/{sort}` and `/{country}/{sort}/{genre}`.
async fn discover(
    ctx: AppContext,
    path: (String, Option<String>, Option<String>),
    params: &std::collections::HashMap<String, String>,
) -> Result<Response> {
    let (country, sort, genre) = path;
    let sort = match sort.as_deref().map(str::to_lowercase).as_deref() {
        Some("latest") => "Newest".to_string(),
        Some("hottest" | "popular") => "Hottest".to_string(),
        Some("foryou") | None => "ForYou".to_string(),
        Some("trending") => "Recommend".to_string(),
        Some(_) => sort.unwrap_or_default(),
    };
    let mut wanted = Browse::from_params(params, 500, &sort);
    wanted.country = country;
    wanted.sort = sort;
    wanted.genre = genre.unwrap_or_else(|| "All".to_string());
    listing(&ctx, wanted).await
}

#[debug_handler]
async fn discover_country(
    State(ctx): State<AppContext>,
    Path(country): Path<String>,
    Query(params): Params,
) -> Result<Response> {
    discover(ctx, (country, None, None), &params).await
}

#[debug_handler]
async fn discover_sorted(
    State(ctx): State<AppContext>,
    Path((country, sort)): Path<(String, String)>,
    Query(params): Params,
) -> Result<Response> {
    discover(ctx, (country, Some(sort), None), &params).await
}

#[debug_handler]
async fn discover_genre(
    State(ctx): State<AppContext>,
    Path((country, sort, genre)): Path<(String, String, String)>,
    Query(params): Params,
) -> Result<Response> {
    discover(ctx, (country, Some(sort), Some(genre)), &params).await
}

async fn find(
    up: &Upstream,
    query: &str,
    kind: u32,
    page: u32,
) -> crate::sources::SourceResult<Value> {
    let body = json!({ "keyword": query, "page": page.max(1), "perPage": 24, "subjectType": kind });
    let data = up.client.search_with(&up.options, &body).await?;
    let items: Vec<Value> = list(&data["items"])
        .iter()
        .map(|subject| {
            json!({
                "id": subject["subjectId"],
                "title": subject["title"],
                "cover": subject["cover"]["url"],
                "rating": subject["imdbRatingValue"],
                "releaseDate": subject["releaseDate"],
                "genre": subject["genre"],
                "type": if subject["subjectType"] == 1 { "movie" } else { "tv" },
            })
        })
        .collect();
    let pager = &data["pager"];
    Ok(json!({
        "page": if pager["page"].is_null() { json!(page) } else { pager["page"].clone() },
        "hasNext": pager["hasMore"].as_bool().unwrap_or(false),
        "items": items,
    }))
}

#[debug_handler]
async fn search(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let Some(query) = text(&params, "q") else {
        return api::fail(StatusCode::BAD_REQUEST, "Query required");
    };
    let up = upstream(&ctx).await?;
    let kind = number(&params, "type").unwrap_or(2);
    match find(&up, &query, kind, number(&params, "page").unwrap_or(1)).await {
        Ok(page) => api::ok(page),
        Err(error) => api::upstream(error),
    }
}

/// Everything crawled so far, a page at a time. The crawl runs in the
/// background and is started here when there is nothing fresh to serve.
#[debug_handler]
async fn library(State(ctx): State<AppContext>, Query(params): Params) -> Result<Response> {
    let items = hitv_library::cached(&ctx).await?;
    if items.is_empty() && hitv_library::claim_build(&ctx).await? {
        LibraryWorker::perform_later(&ctx, LibraryArgs {}).await?;
    }
    let page = number(&params, "page").unwrap_or(1).max(1) as usize;
    let page_size = number(&params, "pageSize").unwrap_or(5000).max(1) as usize;
    let start = (page - 1).saturating_mul(page_size);
    let end = start.saturating_add(page_size).min(items.len());
    api::ok(json!({
        "count": items.len(),
        "page": page,
        "pageSize": page_size,
        "totalPages": items.len().div_ceil(page_size),
        "hasNext": end < items.len(),
        "items": items.get(start..end).unwrap_or_default(),
    }))
}

/// A title without its year, season or episode decorations.
fn clean_title(title: &str) -> String {
    let patterns = [
        r"\s*\(\d{4}\)",
        r"(?i)\s*Season\s*\d+",
        r"(?i)\s*S\d+",
        r"(?i)\s*-\s*Ep.*",
    ];
    let mut cleaned = title.to_string();
    for pattern in patterns {
        if let Ok(re) = Regex::new(pattern) {
            cleaned = re.replace_all(&cleaned, "").into_owned();
        }
    }
    cleaned.trim().to_string()
}

/// The backdrop, synopsis and rating TMDB has for a listed drama, when its
/// best match is the same show: a variety show, or one from the same year
/// give or take one.
async fn tmdb_artwork(up: &Upstream, api_key: &str, item: &Value) -> Option<Value> {
    let title = clean_title(item["title"].as_str()?);
    let found = tmdb::search(up.client.http(), api_key, "tv", &title)
        .await
        .ok()?;
    let best = found.first()?;
    let genre = item["genre"].as_str().unwrap_or_default().to_lowercase();
    let variety = genre.contains("reality") || genre.contains("variety");
    let year = |value: &Value| {
        value
            .as_str()
            .and_then(|date| date.split('-').next()?.parse::<i32>().ok())
    };
    let same_year = matches!((year(&item["year"]), year(&best["first_air_date"])), (Some(a), Some(b)) if (a - b).abs() <= 1);
    if !variety && !same_year {
        return None;
    }
    let mut enriched = item.clone();
    enriched["tmdbId"] = best["id"].clone();
    enriched["description"] = best["overview"].clone();
    enriched["enriched"] = true.into();
    if let Some(rating) = best["vote_average"].as_f64().filter(|rating| *rating > 0.0) {
        enriched["rating"] = rating.to_string().into();
    }
    if let Some(path) = best["backdrop_path"].as_str() {
        enriched["cover"] = format!("https://image.tmdb.org/t/p/original{path}").into();
        enriched["isBackdrop"] = true.into();
    } else if let Some(path) = best["poster_path"].as_str() {
        enriched["cover"] = format!("https://image.tmdb.org/t/p/w780{path}").into();
        enriched["isBackdrop"] = false.into();
    }
    Some(enriched)
}

/// Recent Korean dramas with TMDB artwork. Needs a TMDB key; without one
/// there is nothing to show, because the listings carry posters only.
#[debug_handler]
async fn hero(State(ctx): State<AppContext>) -> Result<Response> {
    if let Some(cached) = ctx.cache.get::<Value>(HERO_CACHE_KEY).await? {
        return format::json(cached);
    }
    let up = upstream(&ctx).await?;
    let Some(api_key) = up
        .config
        .get("tmdbApiKeys")
        .and_then(|keys| keys[0].as_str())
    else {
        return api::ok(json!({ "count": 0, "items": [] }));
    };
    let korean = |sort: &str, year: Option<&str>| Browse {
        page: 1,
        page_size: 24,
        country: "Korea".to_string(),
        category: "Drama".to_string(),
        genre: "All".to_string(),
        sort: sort.to_string(),
        year: year.map(str::to_string),
    };
    let wanted = [
        korean("Newest", Some("2026")),
        korean("Newest", Some("2025")),
        korean("Recommend", None),
    ];
    let pages = join_all(wanted.iter().map(|wanted| browse(&up, wanted))).await;

    let mut candidates: Vec<Value> = Vec::new();
    for page in pages.into_iter().flatten() {
        for item in list(&page["items"]) {
            if !candidates.iter().any(|known| known["id"] == item["id"]) {
                candidates.push(item.clone());
            }
        }
    }
    let mut slides: Vec<Value> = Vec::new();
    for batch in candidates.chunks(5) {
        if slides.len() >= HERO_CANDIDATES {
            break;
        }
        let found = join_all(batch.iter().map(|item| tmdb_artwork(&up, api_key, item))).await;
        slides.extend(found.into_iter().flatten());
    }
    // Wide backdrops first: they fill the hero better than posters.
    slides.sort_by_key(|slide| slide["isBackdrop"] != true);
    slides.truncate(HERO_SLIDES);

    let reply = json!({ "success": true, "count": slides.len(), "items": slides });
    if !slides.is_empty() {
        ctx.cache
            .insert_with_expiry(HERO_CACHE_KEY, &reply, HERO_TTL)
            .await?;
    }
    format::json(reply)
}

/// A show's title, synopsis and episode list. Ids from the HiTV website are
/// not numeric; those are resolved through the page title and a search.
pub async fn detail(up: &Upstream, id: &str) -> Option<Value> {
    if !id.chars().all(|c| c.is_ascii_digit()) {
        let title = web_title(up, id).await;
        if let Some(title) = &title {
            let found = find(up, title, 2, 1).await.ok();
            let numeric = found
                .as_ref()
                .and_then(|page| page["items"][0]["id"].as_str());
            if let Some(numeric) =
                numeric.filter(|numeric| numeric.chars().all(|c| c.is_ascii_digit()))
            {
                return Box::pin(detail(up, numeric)).await;
            }
        }
        return Some(
            json!({ "id": id, "title": title.unwrap_or_else(|| "Unknown".to_string()), "episodes": [] }),
        );
    }
    let Ok(data) = up.client.detail_by_id(&up.options, id).await else {
        return Some(json!({ "id": id, "title": "Unknown", "episodes": [] }));
    };
    let subject = &data["subject"];
    if !subject.is_object() {
        return None;
    }
    let episodes: Vec<Value> = list(&data["resource"]["seasons"])
        .iter()
        .flat_map(|season| 1..=season["maxEp"].as_u64().unwrap_or(0))
        .map(|number| {
            json!({
                "number": number,
                "title": format!("Episode {number}"),
                "id": format!("{}-{number}", subject["subjectId"].as_str().unwrap_or(id)),
            })
        })
        .collect();
    Some(json!({
        "id": subject["subjectId"],
        "title": subject["title"],
        "description": subject["description"],
        "cover": subject["cover"]["url"],
        "detailPath": subject["detailPath"],
        "episodes": episodes,
    }))
}

/// The show title from its page on the HiTV website.
async fn web_title(up: &Upstream, web_id: &str) -> Option<String> {
    if !web_id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    let html = up
        .client
        .http()
        .get(format!("https://home.hitv.vip/series/{web_id}/1"))
        .header("User-Agent", WEB_PAGE_USER_AGENT)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .ok()?
        .text()
        .await
        .ok()?;
    let raw = html.split_once("<title>")?.1.split_once("</title>")?.0;
    let title = raw
        .split("(Ep")
        .next()?
        .split("-Ep")
        .next()?
        .split(" - ")
        .next()?
        .trim();
    (!title.is_empty()).then(|| title.to_string())
}

#[debug_handler]
async fn info(State(ctx): State<AppContext>, Path(id): Path<String>) -> Result<Response> {
    let up = upstream(&ctx).await?;
    match detail(&up, &id).await {
        Some(show) => api::ok(show),
        None => api::fail(StatusCode::NOT_FOUND, "Not found"),
    }
}

fn names(names: &'static [&'static str]) -> axum::routing::MethodRouter<AppContext> {
    get(move || async move { format::json(names) })
}

#[debug_handler]
async fn categories() -> Result<Response> {
    format::json(CATEGORIES.iter().map(|(name, _)| *name).collect::<Vec<_>>())
}

/// Streams for one episode, gathered from the providers that carry the show.
#[debug_handler]
async fn play(
    State(ctx): State<AppContext>,
    Path((id, episode)): Path<(String, String)>,
    Query(params): Params,
    headers: HeaderMap,
) -> Result<Response> {
    let mut id = id;
    let mut title = text(&params, "title");
    // A slug such as `the-judge-from-hell-4180063205928174912` carries both.
    if let Some((words, numeric)) = id.rsplit_once('-') {
        if !numeric.is_empty() && numeric.chars().all(|c| c.is_ascii_digit()) {
            title = title.or_else(|| Some(words.replace('-', " ")));
            id = numeric.to_string();
        }
    }
    let episode_number: u32 = episode.trim().parse().unwrap_or(1);
    let up = upstream(&ctx).await?;
    let finish = |streams: Vec<Value>| -> Result<Vec<Value>> {
        if proxy::enabled(&up.config) {
            proxy::wrap(&ctx, streams, &proxy::server_url(&up.config, &headers))
        } else {
            Ok(streams)
        }
    };

    let cached = cache::get(&ctx, "hitv", &id, 1, episode_number).await?;
    if !cached.is_empty() {
        return api::ok(
            json!({ "source": "cache", "episode": episode, "streams": finish(cached)? }),
        );
    }

    let show = detail(&up, &id).await;
    let known = show
        .as_ref()
        .and_then(|show| show["title"].as_str())
        .map(str::to_string);
    let Some(title) = title
        .or(known)
        .filter(|title| !title.is_empty() && title != "Unknown")
    else {
        return api::fail(
            StatusCode::NOT_FOUND,
            "Show title not found. Please provide ?title= param.",
        );
    };
    let path = show.as_ref().and_then(|show| show["detailPath"].as_str());

    // The show's own entry, then whichever entry a search by title finds.
    let by_path = async {
        match path {
            Some(path) => {
                up.client
                    .stream_list(&up.options, "Nova", &id, path, 1, episode_number)
                    .await
            }
            None => Vec::new(),
        }
    };
    let by_title = async {
        match up.client.find_title(&up.options, &title, 2).await {
            Some((found, found_path)) if found != id => {
                up.client
                    .stream_list(
                        &up.options,
                        "MovieBox",
                        &found,
                        &found_path,
                        1,
                        episode_number,
                    )
                    .await
            }
            _ => Vec::new(),
        }
    };
    let (mut streams, more) = futures::join!(by_path, by_title);
    streams.extend(more);

    if !streams.is_empty() {
        cache::add(&ctx, "hitv", &id, 1, episode_number, &streams).await?;
    }
    api::ok(
        json!({ "id": id, "episode": episode, "count": streams.len(), "streams": finish(streams)? }),
    )
}

/// HiTV's routes under a prefix; the same listings also answer as `/api/sflix`.
pub fn routes_at(prefix: &str) -> Routes {
    Routes::new()
        .prefix(prefix)
        .add("/browse", get(browse_any))
        .add("/latest", dramas("Newest"))
        .add("/trending", dramas("Recommend"))
        .add("/search", get(search))
        .add("/library", get(library))
        .add("/hero", get(hero))
        .add("/drama", get(drama))
        .add("/info/{id}", get(info))
        .add("/countries", names(&COUNTRIES))
        .add("/categories", get(categories))
        .add("/genres", names(&GENRES))
        .add("/sorts", names(&SORTS))
        .add("/play/{id}/{episode}", get(play))
        .add("/{country}", get(discover_country))
        .add("/{country}/{sort}", get(discover_sorted))
        .add("/{country}/{sort}/{genre}", get(discover_genre))
}

pub fn routes() -> Routes {
    routes_at("/api/hitv")
}
