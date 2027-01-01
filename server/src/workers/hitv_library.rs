//! Crawls the HiTV listings into one library, in the background: every
//! category, country and sort order, ten pages deep.

use std::time::Duration;

use loco_rs::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
    controllers::{
        hitv::{browse, Browse},
        moviebox::upstream,
    },
    sources::moviebox::list,
};

const LIBRARY_KEY: &str = "hitv:library";
const BUILDING_KEY: &str = "hitv:library:building";
const LIBRARY_TTL: Duration = Duration::from_secs(12 * 3600);
/// A crawl that died is retried after this long.
const BUILD_CLAIM_TTL: Duration = Duration::from_secs(30 * 60);

const CATEGORIES: [&str; 3] = ["Drama", "Movie", "Variety"];
const COUNTRIES: [&str; 6] = ["Korea", "China", "Thailand", "Japan", "Vietnam", "Others"];
const SORTS: [&str; 2] = ["Hottest", "Newest"];
const PAGES: u32 = 10;
const PAGE_SIZE: u32 = 24;
/// Listings fetched at once, and the pause between such batches, to stay
/// polite to the upstream API.
const BATCH: usize = 2;
const PAUSE: Duration = Duration::from_secs(2);

/// The library as last crawled; empty when there is none yet.
///
/// # Errors
/// When the cache cannot be read.
pub async fn cached(ctx: &AppContext) -> Result<Vec<Value>> {
    Ok(ctx
        .cache
        .get::<Vec<Value>>(LIBRARY_KEY)
        .await?
        .unwrap_or_default())
}

/// Mark a crawl as started. False when one is already running.
///
/// # Errors
/// When the cache cannot be read or written.
pub async fn claim_build(ctx: &AppContext) -> Result<bool> {
    if ctx.cache.contains_key(BUILDING_KEY).await? {
        return Ok(false);
    }
    ctx.cache
        .insert_with_expiry(BUILDING_KEY, &true, BUILD_CLAIM_TTL)
        .await?;
    Ok(true)
}

pub struct Worker {
    pub ctx: AppContext,
}

#[derive(Deserialize, Debug, Serialize)]
pub struct WorkerArgs {}

#[async_trait]
impl BackgroundWorker<WorkerArgs> for Worker {
    fn build(ctx: &AppContext) -> Self {
        Self { ctx: ctx.clone() }
    }

    fn class_name() -> String {
        "HitvLibrary".to_string()
    }

    fn tags() -> Vec<String> {
        Vec::new()
    }

    async fn perform(&self, _args: WorkerArgs) -> Result<()> {
        let up = upstream(&self.ctx).await?;
        let mut wanted: Vec<Browse> = Vec::new();
        for category in CATEGORIES {
            for country in COUNTRIES {
                for sort in SORTS {
                    for page in 1..=PAGES {
                        wanted.push(Browse {
                            page,
                            page_size: PAGE_SIZE,
                            country: country.to_string(),
                            category: category.to_string(),
                            genre: "All".to_string(),
                            sort: sort.to_string(),
                            year: None,
                        });
                    }
                }
            }
        }

        let mut library: Vec<Value> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for batch in wanted.chunks(BATCH) {
            let pages =
                futures::future::join_all(batch.iter().map(|wanted| browse(&up, wanted))).await;
            for (wanted, page) in batch.iter().zip(pages) {
                // A page that fails is skipped; the rest of the crawl still counts.
                let Ok(page) = page else { continue };
                for item in list(&page["items"]) {
                    if seen.insert(item["id"].to_string()) {
                        let mut item = item.clone();
                        item["category"] = wanted.category.as_str().into();
                        library.push(item);
                    }
                }
            }
            tokio::time::sleep(PAUSE).await;
        }
        library.sort_by(|a, b| {
            let date = |item: &Value| item["releaseDate"].as_str().unwrap_or_default().to_string();
            date(b).cmp(&date(a))
        });
        tracing::info!(titles = library.len(), "HiTV library crawl finished");

        if !library.is_empty() {
            self.ctx
                .cache
                .insert_with_expiry(LIBRARY_KEY, &library, LIBRARY_TTL)
                .await?;
        }
        self.ctx.cache.remove(BUILDING_KEY).await?;
        Ok(())
    }
}
