use reqwest::Method;
use serde_json::{Value, json};

use super::OopzApi;
use crate::error::AppResult;

impl OopzApi {
    pub(crate) async fn subscribed_areas(&self) -> AppResult<Value> {
        self.send_json(Method::GET, "/trs/subscribe/v1/list", None)
            .await
    }

    pub(crate) async fn change_subscribed_areas(
        &self,
        sub_list: &[Value],
        create_group: &[String],
        delete_group: &[String],
    ) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({
            "subList": sub_list,
            "createGroup": create_group,
            "deleteGroup": delete_group,
        }))?;
        self.send_json(Method::POST, "/trs/subscribe/v1/change", Some(&body))
            .await
    }

    pub(crate) async fn edit_group_name(&self, group_id: &str, name: &str) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({
            "name": name,
            "groupID": group_id,
        }))?;
        self.send_json(
            Method::POST,
            "/userSubscribeArea/v1/editGroupName",
            Some(&body),
        )
        .await
    }

    pub(crate) async fn area_info(&self, area_id: &str) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("area", area_id)
            .finish();
        let target = format!("/area/v3/info?{query}");
        self.send_json(Method::GET, &target, None).await
    }

    pub(crate) async fn area_channels(&self, area_id: &str) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("area", area_id)
            .finish();
        let target = format!("/client/v1/area/v1/detail/v1/channels?{query}");
        self.send_json(Method::GET, &target, None).await
    }

    pub(crate) async fn voice_members_by_channels(
        &self,
        area_id: &str,
        channels: &[String],
    ) -> AppResult<Value> {
        let body = serde_json::to_string(&serde_json::json!({
            "area": area_id,
            "channels": channels,
        }))?;
        self.send_json(
            Method::POST,
            "/area/v3/channel/membersByChannels",
            Some(&body),
        )
        .await
    }

    pub(crate) async fn person_infos(&self, uids: &[String]) -> AppResult<Value> {
        let body = serde_json::to_string(&serde_json::json!({
            "persons": uids,
            "commonIds": [],
        }))?;
        self.send_json(
            Method::POST,
            "/client/v1/person/v1/personInfos",
            Some(&body),
        )
        .await
    }

    pub(crate) async fn user_area_nicknames(
        &self,
        area_id: &str,
        uids: &[String],
    ) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({
            "area": area_id,
            "uids": uids,
        }))?;
        self.send_json(Method::POST, "/area/v2/getUserAreaNicknames", Some(&body))
            .await
    }

    pub(crate) async fn enter_area(&self, area_id: &str) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("area", area_id)
            .append_pair("recover", "false")
            .finish();
        let target = format!("/client/v1/area/v1/enter?{query}");
        let body = serde_json::to_string(&json!({
            "area": area_id,
            "recover": false,
        }))?;
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    pub(crate) async fn area_members(
        &self,
        area_id: &str,
        offset_start: u64,
        offset_end: u64,
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("area", area_id)
            .append_pair("offsetStart", &offset_start.to_string())
            .append_pair("offsetEnd", &offset_end.to_string())
            .finish();
        let target = format!("/area/v3/members?{query}");
        self.send_json(Method::GET, &target, None).await
    }

    #[cfg(windows)]
    pub(crate) async fn person_infos_by_common(&self, common_ids: &[String]) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({
            "persons": [],
            "commonIds": common_ids,
        }))?;
        self.send_json(
            Method::POST,
            "/client/v1/person/v1/personInfos",
            Some(&body),
        )
        .await
    }

    pub(crate) async fn areas_unread(&self, areas: &[String]) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({ "areas": areas }))?;
        self.send_json(Method::POST, "/im/session/v1/areasUnread", Some(&body))
            .await
    }

    pub(crate) async fn areas_mention_unread(&self, areas: &[String]) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({ "areas": areas }))?;
        self.send_json(
            Method::POST,
            "/im/session/v1/areasMentionUnread",
            Some(&body),
        )
        .await
    }
}
