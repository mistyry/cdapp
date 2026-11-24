use serde_json::{Value, json};

use super::{Api, str_field};
use crate::error::AppResult;

const GOLIVE_ITEMS: [i64; 2] = [10015, 10016];

pub(super) fn golive_active(data: &Value, now: u64) -> bool {
    data.get("items")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|i| {
            i.get("id")
                .and_then(Value::as_i64)
                .is_some_and(|id| GOLIVE_ITEMS.contains(&id))
        })
        .filter_map(|i| i.get("expire").and_then(Value::as_u64))
        .any(|e| e > now)
}

#[allow(clippy::missing_errors_doc)]
impl Api {
    pub async fn gateway_url(&self) -> AppResult<String> {
        let data = self
            .get("/api/v3/gateway/index", &[("compress", "1")])
            .await?;
        str_field(&data, "url")
    }

    pub async fn voice_gateway(&self, channel_id: &str, password: &str) -> AppResult<String> {
        let body = json!({
            "invisible_join": false, "ip_discovery": [], "password": password,
            "streaming": "[null,null,\"\",\"\"]",
        });
        let data = self
            .post(&format!("/api/v2/channels/token/{channel_id}"), &body)
            .await?;
        str_field(&data, "gateway_url")
    }

    pub async fn golive_owned(&self) -> AppResult<bool> {
        let data = self.get("/api/v3/product/golive-info", &()).await?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Ok(golive_active(&data, now))
    }
}
