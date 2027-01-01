use crate::engine::clients::tmdb::TmdbNormalizedInfo;
use crate::engine::models::StreamResult;
use crate::engine::providers::vixsrc::VixsrcClient;
use crate::engine::providers::StreamProvider;
use anyhow::Result;
use async_trait::async_trait;
use std::sync::Arc;

pub struct VixsrcProvider {
    vixsrc: Arc<VixsrcClient>,
}

impl VixsrcProvider {
    pub fn new(vixsrc: Arc<VixsrcClient>) -> Self {
        Self { vixsrc }
    }
}

#[async_trait]
impl StreamProvider for VixsrcProvider {
    fn name(&self) -> &'static str {
        "Aura"
    }
    fn real_name(&self) -> &'static str {
        "vixsrc"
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
        self.vixsrc
            .get_streams_normalized(
                tmdb_info.id,
                media_type,
                season,
                episode,
                Some(&tmdb_info.title),
            )
            .await
    }
}
