use serde_json::Value;

use crate::error::AppResult;
use crate::oopz::api::OopzApi;

#[async_trait::async_trait]
pub(in crate::activity::sync) trait OopzClient: Send + Sync {
    async fn general_settings(&self) -> AppResult<Value>;
    async fn public_cdn_json(&self, raw_url: &str) -> AppResult<Value>;
    async fn save_playing_state(
        &self,
        playing_state: &str,
        game_id: Option<i64>,
        music_state: &str,
        song_state: &str,
        display: &str,
    ) -> AppResult<()>;
}

#[async_trait::async_trait]
impl OopzClient for OopzApi {
    async fn general_settings(&self) -> AppResult<Value> {
        Self::general_settings(self).await
    }

    async fn public_cdn_json(&self, raw_url: &str) -> AppResult<Value> {
        Self::public_cdn_json(self, raw_url).await
    }

    async fn save_playing_state(
        &self,
        playing_state: &str,
        game_id: Option<i64>,
        music_state: &str,
        song_state: &str,
        display: &str,
    ) -> AppResult<()> {
        Self::save_playing_state(
            self,
            playing_state,
            game_id,
            music_state,
            song_state,
            display,
        )
        .await
    }
}
