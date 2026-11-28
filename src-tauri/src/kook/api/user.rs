use serde_json::Value;

use super::Api;
use crate::error::{AppError, AppResult};

pub(super) fn valid_user_id(user_id: &str) -> AppResult<&str> {
    let trimmed = user_id.trim();
    if trimmed.is_empty()
        || matches!(trimmed, "." | "..")
        || trimmed
            .chars()
            .any(|c| matches!(c, '/' | '?' | '#' | '\\' | '%') || c.is_whitespace())
    {
        return Err(AppError::Format("用户 ID 无效".into()));
    }
    Ok(trimmed)
}

#[allow(clippy::missing_errors_doc)]
impl Api {
    pub async fn user_detail(&self, user_id: &str, guild_id: Option<&str>) -> AppResult<Value> {
        let uid = valid_user_id(user_id)?;
        let path = format!("/api/v2/users/{uid}");
        let mut query = Vec::new();
        if let Some(gid) = guild_id.map(str::trim).filter(|s| !s.is_empty()) {
            query.push(("guild_id", gid));
        }
        self.get(&path, &query).await
    }

    pub async fn personal_panel(&self, user_id: &str, guild_id: Option<&str>) -> AppResult<Value> {
        let uid = valid_user_id(user_id)?;
        let mut query = vec![("user_id", uid)];
        if let Some(gid) = guild_id.map(str::trim).filter(|s| !s.is_empty()) {
            query.push(("guild_id", gid));
        }
        self.get("/api/v3/user/get-personal-panel", &query).await
    }
}
