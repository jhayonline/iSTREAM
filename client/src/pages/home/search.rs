//! Catalogue lookups for each source tab, normalised into display cards.

use crate::api::{self, list, pick, text, truthy, year_of};
use crate::js::encode;
use serde_json::Value;

#[derive(Clone, PartialEq)]
pub struct MediaCard {
    pub id: String,
    pub title: String,
    pub image: Option<String>,
    pub rating: String,
    pub year: String,
    pub genre: String,
    pub path: String,
    /// `movie`, `tv` or `series`, inferred when the API does not say.
    pub kind: String,
    /// The type exactly as the API reported it (may be empty).
    pub raw_kind: String,
    pub subject_type: String,
    pub from_moviebox: bool,
}

#[derive(Clone, PartialEq)]
pub struct MatchCard {
    /// AiSports match id, or the LiveTV match page URL.
    pub target: String,
    pub title: String,
    pub ai: bool,
    pub team1_logo: Option<String>,
    pub team2_logo: Option<String>,
    pub live: bool,
    pub detail: String,
}

/// A titled row of cards, as the home feed groups them.
#[derive(Clone, PartialEq)]
pub struct Rail {
    pub title: String,
    pub cards: Vec<Card>,
}

#[derive(Clone, PartialEq)]
pub enum Card {
    Media(MediaCard),
    Match(MatchCard),
}

pub struct Query {
    pub source: &'static str,
    pub category: &'static str,
    pub page: u32,
    pub text: String,
    pub genre: String,
    pub sort: String,
    pub sport_id: String,
    pub status: String,
    pub channel: String,
    pub tmdb_type: String,
}

pub enum Outcome {
    Cards { cards: Vec<Card>, has_next: bool },
    Rails(Vec<Rail>),
    /// The search text was a TMDB id: open its streams directly.
    OpenTmdb(String),
    /// Nothing to show, with an explanation for the user.
    Rejected(&'static str),
}

/// An AiSports match id typed or pasted into the search box (bare, `id=…` or `detail/…`).
pub fn direct_match_id(query: &str) -> Option<String> {
    let digits = |s: &str| -> Option<String> {
        let run: String = s.chars().take_while(char::is_ascii_digit).collect();
        (run.len() >= 15).then_some(run)
    };
    if !query.is_empty() && query.chars().all(|c| c.is_ascii_digit()) {
        return digits(query);
    }
    for marker in ["id=", "detail/"] {
        if let Some(found) =
            query.match_indices(marker).find_map(|(at, _)| digits(&query[at + marker.len()..]))
        {
            return Some(found);
        }
    }
    None
}

pub async fn run(query: &Query) -> Result<Outcome, String> {
    let q = query.text.as_str();
    let page = query.page;
    let cards = |cards| Outcome::Cards { cards, has_next: false };

    Ok(match query.source {
        "hitv" => {
            let url = if q.is_empty() {
                format!(
                    "/api/hitv/browse?genre={}&sort={}&pageSize=28&page={page}",
                    encode(&query.genre),
                    encode(&query.sort)
                )
            } else {
                format!("/api/hitv/search?q={}", encode(q))
            };
            let data = api::get_json(&url).await?;
            cards(media_cards(&list(&data["items"]), false, None))
        }
        "moviebox" => moviebox(query).await?,
        "aisports" => {
            let status = match query.status.as_str() {
                "live" => 1,
                "upcoming" => 2,
                _ => 0,
            };
            let mut url = format!("/api/aisports/list/0?status={status}");
            if !q.is_empty() {
                url.push_str(&format!("&type={}", encode(q)));
            }
            let mut found = ai_cards(&ai_matches(&api::get_json(&url).await?));
            // The server-side type filter is strict; fall back to matching team names.
            if !q.is_empty() && found.is_empty() {
                let all = ai_matches(&api::get_json("/api/aisports/list/0?status=0").await?);
                let needle = q.to_lowercase();
                let hits: Vec<Value> = all
                    .into_iter()
                    .filter(|m| {
                        format!(
                            "{} {}",
                            m["team1"]["name"].as_str().unwrap_or_default(),
                            m["team2"]["name"].as_str().unwrap_or_default()
                        )
                        .to_lowercase()
                        .contains(&needle)
                    })
                    .collect();
                found = ai_cards(&hits);
            }
            cards(found)
        }
        "livetv" => {
            let url = if query.sport_id.is_empty() {
                "/api/livetv/matches".to_string()
            } else {
                format!("/api/livetv/matches?sportId={}", encode(&query.sport_id))
            };
            let data = api::get_json(&url).await?;
            let found = list(&data["matches"])
                .iter()
                .filter(|m| match query.status.as_str() {
                    "live" => truthy(&m["isLive"]),
                    "upcoming" => !truthy(&m["isLive"]),
                    _ => true,
                })
                .map(|m| {
                    Card::Match(MatchCard {
                        target: pick(m, &["url"]).unwrap_or_default(),
                        title: pick(m, &["title"]).unwrap_or_else(|| "Live Match".into()),
                        ai: false,
                        team1_logo: None,
                        team2_logo: None,
                        live: truthy(&m["isLive"]),
                        detail: pick(m, &["league", "timeText"]).unwrap_or_else(|| "Sports".into()),
                    })
                })
                .collect();
            cards(found)
        }
        "tmdb" => {
            if !q.is_empty() {
                return Ok(if q.parse::<f64>().is_ok() {
                    Outcome::OpenTmdb(q.to_string())
                } else {
                    Outcome::Rejected(
                        "Please enter a numeric TMDB ID for direct lookup, or browse popular items.",
                    )
                });
            }
            let kind = query.tmdb_type.as_str();
            let data =
                api::get_json(&format!("/api/tmdb/popular?type={kind}&page={page}")).await?;
            let found = list(&data["results"])
                .iter()
                .map(|i| {
                    Card::Media(MediaCard {
                        id: pick(i, &["id"]).unwrap_or_default(),
                        title: pick(i, &["title", "name"]).unwrap_or_else(|| "Untitled".into()),
                        image: pick(i, &["poster_path"])
                            .map(|p| format!("https://image.tmdb.org/t/p/w500{p}")),
                        rating: pick(i, &["vote_average"]).unwrap_or_default(),
                        year: pick(i, &["release_date", "first_air_date"])
                            .map(|d| year_of(&d))
                            .unwrap_or_default(),
                        genre: String::new(),
                        path: String::new(),
                        kind: if kind == "movie" { "movie" } else { "series" }.to_string(),
                        raw_kind: if kind == "movie" { "movie" } else { "series" }.to_string(),
                        subject_type: String::new(),
                        from_moviebox: false,
                    })
                })
                .collect();
            cards(found)
        }
        "kisskh" | "dramacool" => {
            let base = if query.source == "kisskh" { "kdrama" } else { "dramacool" };
            let url = if q.is_empty() {
                format!("/api/{base}/latest?page={page}")
            } else {
                format!("/api/{base}/search?q={}", encode(q))
            };
            let data = api::get_json(&url).await?;
            let results =
                if data["results"].is_array() { &data["results"] } else { &data["data"] };
            cards(media_cards(&list(results), false, None))
        }
        _ => cards(Vec::new()),
    })
}

async fn moviebox(query: &Query) -> Result<Outcome, String> {
    let page = query.page;
    let category = query.category;
    let url = if !query.text.is_empty() {
        format!("/api/moviebox/search?keyword={}&page={page}", encode(&query.text))
    } else {
        match category {
            "home" => "/api/moviebox/home".to_string(),
            "trending" => "/api/moviebox/trending".to_string(),
            "shorts" => format!("/api/moviebox/shorts?page={page}"),
            "bollywood" => format!("/api/moviebox/bollywood?page={page}"),
            "kdrama" => format!("/api/moviebox/filter?channelId=2&country=Korea&page={page}"),
            "cdrama" => format!("/api/moviebox/filter?channelId=2&country=China&page={page}"),
            "sa" | "thai" | "turkish" | "western" | "animation" | "black-shows" => {
                format!("/api/moviebox/{category}")
            }
            _ => format!("/api/moviebox/discover?channelId={}", encode(&query.channel)),
        }
    };
    let data = api::get_json(&url).await?;

    // The home feed arrives as titled sections; keep them as rails.
    if query.text.is_empty() && category == "home" && data["sections"].is_array() {
        let rails: Vec<Rail> = list(&data["sections"])
            .iter()
            .map(|section| Rail {
                title: pick(section, &["title"])
                    .unwrap_or_default()
                    .trim_end_matches(|c: char| !c.is_alphanumeric() && !matches!(c, ']' | ')'))
                    .to_string(),
                cards: media_cards(&list(&section["items"]), true, None),
            })
            .filter(|rail| !rail.cards.is_empty())
            .collect();
        if !rails.is_empty() {
            return Ok(Outcome::Rails(rails));
        }
    }

    // Some endpoints return a flat `items` list, others rails grouped in `sections`.
    let flat_first = matches!(
        category,
        "trending" | "sa" | "thai" | "turkish" | "western" | "animation" | "black-shows"
            | "shorts" | "bollywood"
    );
    let sections = || -> Vec<Value> {
        list(&data["sections"]).iter().flat_map(|s| list(&s["items"])).collect()
    };
    let raw = if flat_first && data["items"].is_array() {
        list(&data["items"])
    } else if data["sections"].is_array() {
        sections()
    } else if data["items"].is_array() {
        list(&data["items"])
    } else {
        list(&data["data"])
    };
    let forced = (category == "shorts" && data["items"].is_array()).then_some("tv");
    Ok(Outcome::Cards {
        cards: media_cards(&raw, true, forced),
        has_next: truthy(&data["hasNext"]),
    })
}

fn media_cards(items: &[Value], from_moviebox: bool, forced_kind: Option<&str>) -> Vec<Card> {
    items
        .iter()
        .map(|item| {
            let raw_kind =
                forced_kind.map(str::to_string).or_else(|| pick(item, &["type"])).unwrap_or_default();
            let kind = if raw_kind.is_empty() {
                if item["subjectType"].as_i64() == Some(1) { "movie" } else { "tv" }.to_string()
            } else {
                raw_kind.clone()
            };
            Card::Media(MediaCard {
                id: pick(item, &["id", "tmdbId"]).unwrap_or_default(),
                title: pick(item, &["title", "name"]).unwrap_or_else(|| "Untitled".into()),
                image: pick(item, &["cover", "thumbnail", "image", "poster"]),
                rating: pick(item, &["rating", "score"]).unwrap_or_default(),
                year: pick(item, &["releaseDate"])
                    .map(|d| year_of(&d))
                    .or_else(|| pick(item, &["year"]))
                    .unwrap_or_default(),
                genre: pick(item, &["genre"]).unwrap_or_default().replace(',', ", "),
                path: pick(item, &["detailPath"]).unwrap_or_default(),
                kind,
                raw_kind,
                subject_type: text(&item["subjectType"]).unwrap_or_default(),
                from_moviebox,
            })
        })
        .collect()
}

/// AiSports returns matches flat, under `matchList`, or grouped by league.
fn ai_matches(payload: &Value) -> Vec<Value> {
    if payload["matchList"].is_array() {
        return list(&payload["matchList"]);
    }
    let groups = list(&payload["list"]);
    let grouped = groups.first().is_some_and(|g| g["matchList"].is_array());
    if !grouped {
        return groups;
    }
    groups
        .iter()
        .flat_map(|group| {
            let league = pick(&group["league"], &["name"])
                .or_else(|| text(&group["league"]))
                .unwrap_or_default();
            list(&group["matchList"]).into_iter().map(move |mut m| {
                m["_leagueName"] = Value::String(league.clone());
                m
            })
        })
        .collect()
}

fn ai_cards(matches: &[Value]) -> Vec<Card> {
    matches
        .iter()
        .filter_map(|m| {
            let id = text(&m["id"])?;
            let name = |team: &Value, fallback: &str| {
                pick(team, &["name"]).unwrap_or_else(|| fallback.to_string())
            };
            let status = m["status"].as_str().unwrap_or_default();
            Some(Card::Match(MatchCard {
                target: id,
                title: format!("{} vs {}", name(&m["team1"], "Team 1"), name(&m["team2"], "Team 2")),
                ai: true,
                team1_logo: pick(&m["team1"], &["avatar", "logo"]),
                team2_logo: pick(&m["team2"], &["avatar", "logo"]),
                live: status == "MatchLive" || status == "MatchIng" || m["statusLive"] == 1,
                detail: pick(&m["league"], &["name"])
                    .or_else(|| text(&m["league"]))
                    .or_else(|| text(&m["_leagueName"]))
                    .unwrap_or_else(|| "Sports".into()),
            }))
        })
        .collect()
}
