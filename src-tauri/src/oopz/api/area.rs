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

    pub(crate) async fn general_settings(&self) -> AppResult<Value> {
        let target = format!(
            "/general/v3/settings?oopzChannel=Web&versionNo={}",
            super::APP_VERSION_NUMBER
        );
        self.send_json(Method::GET, &target, None).await
    }

    pub(crate) async fn public_cdn_json(&self, raw_url: &str) -> AppResult<Value> {
        let parsed = validate_public_cdn_url(raw_url)?;
        let bytes = self
            .http
            .get(parsed)
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub(crate) async fn save_playing_state(
        &self,
        playing_state: &str,
        game_id: Option<i64>,
        music_state: &str,
        song_state: &str,
        display: &str,
    ) -> AppResult<()> {
        let truncated_song: String = song_state.chars().take(30).collect();
        let body = serde_json::to_string(&json!({
            "playingState": playing_state,
            "selectorId": Value::Null,
            "gameId": game_id,
            "musicState": music_state,
            "songState": truncated_song,
            "display": display,
        }))?;
        self.send_json(Method::POST, "/person/v1/playingState/save", Some(&body))
            .await
            .map(drop)
    }
}

pub(super) fn validate_public_cdn_url(raw_url: &str) -> AppResult<url::Url> {
    let parsed = url::Url::parse(raw_url)
        .map_err(|_| crate::error::AppError::Format("配置链接无效".into()))?;
    let host = parsed.host_str().unwrap_or_default();
    if parsed.scheme() != "https" || (host != "oopz.cn" && !host.ends_with(".oopz.cn")) {
        return Err(crate::error::AppError::Other("不支持的配置域名".into()));
    }
    Ok(parsed)
}
