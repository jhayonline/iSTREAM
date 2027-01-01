use crate::engine::clients::tmdb::TmdbNormalizedInfo;
use crate::engine::models::StreamResult;
use crate::engine::providers::dramacool::DramacoolClient;
use crate::engine::providers::StreamProvider;
use anyhow::Result;
use async_trait::async_trait;
use std::sync::Arc;

pub struct DramacoolProvider {
    client: Arc<DramacoolClient>,
}

impl DramacoolProvider {
    pub fn new(client: Arc<DramacoolClient>) -> Self {
        Self { client }
    }
}

#[async_trait]
impl StreamProvider for DramacoolProvider {
    fn name(&self) -> &'static str {
        "Orient"
    }
    fn real_name(&self) -> &'static str {
        "dramacool"
    }
    fn is_fast(&self) -> bool {
        false
    }
    fn timeout_secs(&self) -> u64 {
        8
    }

    async fn fetch(
        &self,
        tmdb_info: &TmdbNormalizedInfo,
        _media_type: &str,
        season: u32,
        episode: u32,
    ) -> Result<Vec<StreamResult>> {
        self.client
            .get_streams_normalized(&tmdb_info.title, season, episode)
            .await
    }
}
