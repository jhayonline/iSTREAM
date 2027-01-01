use crate::engine::clients::moviebox::MovieBoxClient;
use crate::engine::clients::tmdb::TmdbNormalizedInfo;
use crate::engine::models::StreamResult;
use crate::engine::providers::StreamProvider;
use anyhow::Result;
use async_trait::async_trait;
use std::sync::Arc;

pub struct MovieBoxProvider {
    client: Arc<MovieBoxClient>,
}

impl MovieBoxProvider {
    pub fn new(client: Arc<MovieBoxClient>) -> Self {
        Self { client }
    }
}

#[async_trait]
impl StreamProvider for MovieBoxProvider {
    fn name(&self) -> &'static str {
        "Cinema"
    }
    fn real_name(&self) -> &'static str {
        "moviebox"
    }
    fn is_fast(&self) -> bool {
        true
    }
    fn timeout_secs(&self) -> u64 {
        8
    }

    async fn fetch(
        &self,
        tmdb_info: &TmdbNormalizedInfo,
        media_type: &str,
        season: u32,
        episode: u32,
    ) -> Result<Vec<StreamResult>> {
        self.client
            .get_streams_normalized(
                &tmdb_info.title,
                media_type,
                tmdb_info.year,
                season,
                episode,
            )
            .await
    }
}
