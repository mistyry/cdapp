use serde_json::Value;

use crate::error::AppResult;
use crate::kook::api::Api as KookApi;

#[async_trait::async_trait]
pub(crate) trait KookClient: Send + Sync {
    async fn games(&self) -> AppResult<Value>;
    async fn upsert_custom_game(
        &self,
        name: &str,
        process_name: &str,
        start_time: i64,
    ) -> AppResult<Value>;
    async fn set_custom_game_hidden(&self, game_id: i64, hidden: bool) -> AppResult<()>;
    async fn delete_custom_game(&self, game_id: i64) -> AppResult<()>;
    async fn set_game_activity(&self, game_id: i64, session: &str) -> AppResult<()>;
    async fn set_music_activity(
        &self,
        software: &str,
        singer: &str,
        music_name: &str,
        session: &str,
    ) -> AppResult<()>;
    async fn clear_music_activity(&self, session: &str) -> AppResult<()>;
}

#[async_trait::async_trait]
impl KookClient for KookApi {
    async fn games(&self) -> AppResult<Value> {
        Self::games(self).await
    }

    async fn upsert_custom_game(
        &self,
        name: &str,
        process_name: &str,
        start_time: i64,
    ) -> AppResult<Value> {
        Self::upsert_custom_game(self, name, process_name, start_time).await
    }

    async fn set_custom_game_hidden(&self, game_id: i64, hidden: bool) -> AppResult<()> {
        Self::set_custom_game_hidden(self, game_id, hidden).await
    }

    async fn delete_custom_game(&self, game_id: i64) -> AppResult<()> {
        Self::delete_custom_game(self, game_id).await
    }

    async fn set_game_activity(&self, game_id: i64, session: &str) -> AppResult<()> {
        Self::set_game_activity(self, game_id, session).await
    }

    async fn set_music_activity(
        &self,
        software: &str,
        singer: &str,
        music_name: &str,
        session: &str,
    ) -> AppResult<()> {
        Self::set_music_activity(self, software, singer, music_name, session).await
    }

    async fn clear_music_activity(&self, session: &str) -> AppResult<()> {
        Self::clear_music_activity(self, session).await
    }
}
