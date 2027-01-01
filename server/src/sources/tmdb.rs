//! The Movie Database: titles, years and ids for what the catalogue lists.

use std::time::Duration;

use serde_json::Value;

use super::{SourceError, SourceResult};

const API: &str = "https://api.themoviedb.org/3";

async fn get(
    http: &reqwest::Client,
    api_key: &str,
    path: &str,
    query: &[(&str, String)],
) -> SourceResult<Value> {
    Ok(http
        .get(format!("{API}{path}"))
        .query(query)
        .query(&[("api_key", api_key)])
        .timeout(Duration::from_secs(15))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

fn results(mut body: Value) -> SourceResult<Vec<Value>> {
    match body["results"].take() {
        Value::Array(results) => Ok(results),
        _ => Err(SourceError("TMDB returned no results list".into())),
    }
}

/// Popular titles of one kind (`movie` or `tv`).
///
/// # Errors
/// When TMDB cannot be reached or rejects the key.
pub async fn popular(
    http: &reqwest::Client,
    api_key: &str,
    kind: &str,
    page: u32,
) -> SourceResult<Vec<Value>> {
    results(
        get(
            http,
            api_key,
            &format!("/{kind}/popular"),
            &[("page", page.to_string())],
        )
        .await?,
    )
}

/// Films in cinemas now.
///
/// # Errors
/// When TMDB cannot be reached or rejects the key.
pub async fn now_playing(
    http: &reqwest::Client,
    api_key: &str,
    page: u32,
) -> SourceResult<Vec<Value>> {
    results(
        get(
            http,
            api_key,
            "/movie/now_playing",
            &[("page", page.to_string())],
        )
        .await?,
    )
}

/// Series with an episode airing in the coming week.
///
/// # Errors
/// When TMDB cannot be reached or rejects the key.
pub async fn on_the_air(
    http: &reqwest::Client,
    api_key: &str,
    page: u32,
) -> SourceResult<Vec<Value>> {
    results(
        get(
            http,
            api_key,
            "/tv/on_the_air",
            &[("page", page.to_string())],
        )
        .await?,
    )
}

/// What is trending: `kind` is `all`, `movie` or `tv`; `window` is `day` or
/// `week`.
///
/// # Errors
/// When TMDB cannot be reached or rejects the key.
pub async fn trending(
    http: &reqwest::Client,
    api_key: &str,
    kind: &str,
    window: &str,
    page: u32,
) -> SourceResult<Vec<Value>> {
    results(
        get(
            http,
            api_key,
            &format!("/trending/{kind}/{window}"),
            &[("page", page.to_string())],
        )
        .await?,
    )
}

/// Titles of one kind (`movie`, `tv` or `multi`) matching a query.
///
/// # Errors
/// When TMDB cannot be reached or rejects the key.
pub async fn search(
    http: &reqwest::Client,
    api_key: &str,
    kind: &str,
    query: &str,
) -> SourceResult<Vec<Value>> {
    results(
        get(
            http,
            api_key,
            &format!("/search/{kind}"),
            &[("query", query.to_string())],
        )
        .await?,
    )
}

/// The full record of one title (`kind` is `movie` or `tv`).
///
/// # Errors
/// When TMDB cannot be reached, rejects the key or has no such title.
pub async fn details(
    http: &reqwest::Client,
    api_key: &str,
    kind: &str,
    id: &str,
) -> SourceResult<Value> {
    get(http, api_key, &format!("/{kind}/{id}"), &[]).await
}

/// The IMDb id of a title, when TMDB knows it.
pub async fn imdb_id(
    http: &reqwest::Client,
    api_key: &str,
    kind: &str,
    id: &str,
) -> Option<String> {
    let ids = get(http, api_key, &format!("/{kind}/{id}/external_ids"), &[])
        .await
        .ok()?;
    ids["imdb_id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .map(str::to_string)
}

/// A title and its release year from a `details` record.
#[must_use]
pub fn title_and_year(details: &Value) -> (Option<String>, Option<String>) {
    let text = |keys: [&str; 2]| {
        keys.iter()
            .find_map(|key| details[*key].as_str())
            .filter(|v| !v.is_empty())
    };
    let title = text(["name", "title"]).map(str::to_string);
    let year = text(["release_date", "first_air_date"])
        .and_then(|date| date.split('-').next())
        .map(str::to_string);
    (title, year)
}
