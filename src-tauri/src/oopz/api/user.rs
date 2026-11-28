use reqwest::Method;
use serde_json::Value;

use super::OopzApi;
use crate::error::{AppError, AppResult};

impl OopzApi {
    pub(crate) async fn person_detail(&self, uid: &str) -> AppResult<Value> {
        let uid = uid.trim();
        if uid.is_empty() {
            return Err(AppError::Format("用户 ID 无效".into()));
        }
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("uid", uid)
            .finish();
        let target = format!("/client/v1/person/v1/personDetail?{query}");
        self.send_json(Method::GET, &target, None).await
    }

    pub(crate) async fn area_user_detail(
        &self,
        area_id: &str,
        target_uid: &str,
    ) -> AppResult<Value> {
        let area = area_id.trim();
        let target_uid = target_uid.trim();
        if area.is_empty() || target_uid.is_empty() {
            return Err(AppError::Format("域或用户 ID 无效".into()));
        }
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("area", area)
            .append_pair("target", target_uid)
            .finish();
        let target = format!("/area/v3/userDetail?{query}");
        self.send_json(Method::GET, &target, None).await
    }
}
