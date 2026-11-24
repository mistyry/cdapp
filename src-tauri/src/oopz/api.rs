#[cfg(any(windows, test))]
use std::io::Read;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[cfg(any(windows, test))]
use base64::Engine as _;
#[cfg(any(windows, test))]
use base64::engine::general_purpose::STANDARD as B64;
#[cfg(any(windows, test))]
use flate2::read::ZlibDecoder;
use md5::{Digest, Md5};
use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::crypto;
use crate::error::{AppError, AppResult};
use crate::platform::types::Asset;

pub(crate) const DEFAULT_HOST: &str = "gateway.oopz.cn";
const ALLOWED_HOSTS: &[&str] = &["gateway.oopz.cn", "gateway-n.oopz.cn"];
const APP_VERSION_NUMBER: &str = "91507";
const CLIENT_VERSION: &str = "0.91.507";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OopzProfile {
    pub uid: String,
    pub pid: String,
    pub name: String,
    pub avatar: String,
}

#[derive(Clone)]
pub(crate) struct OopzLoginResult {
    pub(crate) uid: String,
    pub(crate) signature: String,
    pub(crate) signature_near_expired: String,
}

#[must_use]
pub(crate) fn allowed_host(host: &str) -> Option<&'static str> {
    ALLOWED_HOSTS.iter().copied().find(|&h| h == host)
}

#[derive(Clone)]
pub(crate) struct OopzApi {
    http: reqwest::Client,
    base_url: String,
    device_id: String,
    auth: Option<(String, String)>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LoginBody<'a> {
    auto: bool,
    code: &'a str,
    login_type: &'a str,
    phone: &'a str,
    #[serde(rename = "country_code")]
    country_code: &'a str,
    auto_register: bool,
    yunhai_token: &'a str,
    device_id: &'a str,
    device_ram: &'static str,
    device_processor: &'static str,
    logged_in: &'a str,
    os_edition: &'static str,
    os_version: &'static str,
    resolution: &'static str,
    graphics: &'static str,
    client_version: &'static str,
}

impl OopzApi {
    pub(crate) fn new_anon(host: Option<&str>, device_id: String) -> AppResult<Self> {
        let host = host.unwrap_or(DEFAULT_HOST);
        let safe_host =
            allowed_host(host).ok_or_else(|| AppError::Other("不支持的服务地址".into()))?;
        Self::build(format!("https://{safe_host}"), device_id, None)
    }

    pub(crate) fn with_auth(
        host: &str,
        uid: String,
        signature: String,
        device_id: String,
    ) -> AppResult<Self> {
        let safe_host =
            allowed_host(host).ok_or_else(|| AppError::Other("不支持的服务地址".into()))?;
        if uid.is_empty() || signature.is_empty() || device_id.is_empty() {
            return Err(AppError::NotLoggedIn);
        }
        Self::build(
            format!("https://{safe_host}"),
            device_id,
            Some((uid, signature)),
        )
    }

    #[cfg(test)]
    pub(crate) fn with_base_url_for_test(
        base_url: String,
        device_id: String,
        auth: Option<(String, String)>,
    ) -> AppResult<Self> {
        Self::build(base_url, device_id, auth)
    }

    fn build(
        base_url: String,
        device_id: String,
        auth: Option<(String, String)>,
    ) -> AppResult<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        Ok(Self {
            http,
            base_url,
            device_id,
            auth,
        })
    }

    pub(crate) async fn send_sms_code(
        &self,
        phone: &str,
        country_code: &str,
        ticket: &str,
        rand_str: &str,
    ) -> AppResult<()> {
        let body = serde_json::to_string(&serde_json::json!({
            "phone": phone,
            "country_code": country_code,
            "randStr": rand_str,
            "ticket": ticket,
        }))?;
        self.send_json(Method::POST, "/client/v1/sms/v2/sendSmsCode", Some(&body))
            .await?;
        Ok(())
    }

    pub(crate) async fn login_sms(
        &self,
        phone: &str,
        country_code: &str,
        code: &str,
    ) -> AppResult<OopzLoginResult> {
        let body = self.login_payload(code, "SMSCODE", phone, country_code)?;
        let data = self
            .send_json(Method::POST, "/client/v1/login/v2/login", Some(&body))
            .await?;
        parse_login_response(&data)
    }

    pub(crate) async fn login_password(
        &self,
        phone: &str,
        country_code: &str,
        password: &str,
    ) -> AppResult<OopzLoginResult> {
        let encrypted = crypto::encrypt_password(password)?;
        let body = self.login_payload(&encrypted, "PASSWORD", phone, country_code)?;
        let data = self
            .send_json(Method::POST, "/client/v1/login/v2/login", Some(&body))
            .await?;
        parse_login_response(&data)
    }

    pub(crate) async fn auto_login(&self) -> AppResult<OopzLoginResult> {
        let (_, signature) = self.auth.as_ref().ok_or(AppError::NotLoggedIn)?;
        let body = self.login_payload(signature, "SIGNATURE", "", "+86")?;
        let data = self
            .send_json(Method::POST, "/client/v1/login/v1/autoLogin", Some(&body))
            .await?;
        parse_login_response(&data)
    }

    pub(crate) async fn self_detail(&self, uid: &str) -> AppResult<OopzProfile> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("uid", uid)
            .finish();
        let target = format!("/client/v1/person/v2/selfDetail?{query}");
        let data = self.send_json(Method::GET, &target, None).await?;
        let Some(obj) = data.as_object() else {
            return Err(AppError::Format("用户信息格式错误".into()));
        };
        let resolved_uid = obj
            .get("uid")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(uid)
            .to_owned();
        if resolved_uid.is_empty() {
            return Err(AppError::Format("用户信息缺少标识".into()));
        }
        let pid = {
            let p = value_string(obj.get("pid"));
            if p.is_empty() {
                value_string(obj.get("userCommonId"))
            } else {
                p
            }
        };
        Ok(OopzProfile {
            uid: resolved_uid,
            pid,
            name: obj
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            avatar: obj
                .get("avatar")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        })
    }

    pub(crate) async fn login_check(&self) -> AppResult<()> {
        let data = self
            .send_json(Method::GET, "/login/v1/loginCheck", None)
            .await?;
        let result = data.get("checkResult").and_then(Value::as_i64);
        if result == Some(1) {
            Ok(())
        } else {
            Err(AppError::Unauthorized("会话已过期".into()))
        }
    }

    pub(crate) async fn exit(&self) -> AppResult<()> {
        self.send_json(Method::DELETE, "/client/v1/login/v1/exit", None)
            .await?;
        Ok(())
    }

    pub(crate) async fn subscribed_areas(&self) -> AppResult<Value> {
        self.send_json(Method::GET, "/trs/subscribe/v1/list", None)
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

    #[must_use]
    pub(crate) fn auth(&self) -> Option<(&str, &str)> {
        self.auth.as_ref().map(|(u, s)| (u.as_str(), s.as_str()))
    }

    #[must_use]
    pub(crate) fn device_id(&self) -> &str {
        &self.device_id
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

    pub(crate) async fn messages_before(
        &self,
        area_id: &str,
        channel_id: &str,
        size: u32,
        before_msg_id: Option<&str>,
    ) -> AppResult<Value> {
        let query = {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            ser.append_pair("area", area_id)
                .append_pair("channel", channel_id)
                .append_pair("size", &size.to_string());
            if let Some(id) = before_msg_id.filter(|s| !s.is_empty()) {
                ser.append_pair("messageId", id);
            }
            ser.finish()
        };
        let target = format!("/im/session/v2/messageBefore?{query}");
        self.send_json(Method::GET, &target, None).await
    }

    pub(crate) async fn message_details(
        &self,
        is_dm: bool,
        items: &[(&str, &str)],
    ) -> AppResult<Value> {
        if items.is_empty() {
            return Ok(json!({ "images": [], "videos": [] }));
        }
        let path = if is_dm {
            "/im/session/v1/imMessageDetails"
        } else {
            "/im/session/v1/gimMessageDetails"
        };
        let payload: Vec<Value> = items
            .iter()
            .map(|(id, kind)| json!({ "messageId": id, "type": kind }))
            .collect();
        let body = serde_json::to_string(&payload)?;
        self.send_json(Method::POST, path, Some(&body)).await
    }

    pub(crate) async fn message_reactions(
        &self,
        is_dm: bool,
        msg_ids: &[&str],
    ) -> AppResult<Value> {
        if msg_ids.is_empty() {
            return Ok(Value::Array(Vec::new()));
        }
        let path = if is_dm {
            "/im/session/v1/imReactions"
        } else {
            "/im/session/v1/gimReactions"
        };
        let payload: Vec<Value> = msg_ids
            .iter()
            .map(|id| json!({ "messageId": id }))
            .collect();
        let body = serde_json::to_string(&payload)?;
        self.send_json(Method::POST, path, Some(&body)).await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn send_gim_message(
        &self,
        area_id: &str,
        channel_id: &str,
        is_voice: bool,
        content: &str,
        reference_msg_id: Option<&str>,
        attachments: &[Value],
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("a", area_id)
            .append_pair("c", channel_id)
            .finish();
        let ts = now_micros_str();
        let mut msg = serde_json::Map::new();
        msg.insert("area".into(), Value::String(area_id.to_owned()));
        msg.insert("channel".into(), Value::String(channel_id.to_owned()));
        msg.insert("target".into(), Value::String(String::new()));
        msg.insert("clientMessageId".into(), Value::String(ts.clone()));
        msg.insert("timestamp".into(), Value::String(ts));
        msg.insert("isMentionAll".into(), Value::Bool(false));
        msg.insert("mentionList".into(), Value::Array(Vec::new()));
        msg.insert("styleTags".into(), Value::Array(Vec::new()));
        msg.insert(
            "referenceMessageId".into(),
            reference_msg_id
                .filter(|s| !s.is_empty())
                .map_or(Value::Null, |s| Value::String(s.to_owned())),
        );
        msg.insert("animated".into(), Value::Bool(false));
        msg.insert("displayName".into(), Value::String(String::new()));
        msg.insert("duration".into(), json!(0));
        msg.insert("content".into(), Value::String(content.to_owned()));
        msg.insert("attachments".into(), Value::Array(attachments.to_vec()));
        if is_voice {
            msg.insert("channelType".into(), Value::String("VOICE".into()));
        }
        let body = serde_json::to_string(&json!({ "message": Value::Object(msg) }))?;
        let target = format!("/im/session/v2/sendGimMessage?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    pub(crate) async fn edit_gim_message(
        &self,
        area_id: &str,
        channel_id: &str,
        msg_id: &str,
        raw_ts: &str,
        text: &str,
        is_voice: bool,
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("a", area_id)
            .append_pair("c", channel_id)
            .finish();
        let body = build_edit_payload(area_id, channel_id, "", msg_id, raw_ts, text, is_voice)?;
        let target = format!("/im/session/v1/editGimMessage?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    pub(crate) async fn recall_gim(
        &self,
        area_id: &str,
        channel_id: &str,
        msg_id: &str,
        raw_ts: &str,
        is_voice: bool,
    ) -> AppResult<Value> {
        let query = {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            if is_voice {
                ser.append_pair("channelType", "VOICE");
            }
            ser.append_pair("area", area_id)
                .append_pair("channel", channel_id)
                .append_pair("messageId", msg_id)
                .append_pair("timestamp", raw_ts)
                .append_pair("target", "")
                .finish()
        };
        let mut payload = serde_json::Map::new();
        if is_voice {
            payload.insert("channelType".into(), Value::String("VOICE".into()));
        }
        payload.insert("area".into(), Value::String(area_id.to_owned()));
        payload.insert("channel".into(), Value::String(channel_id.to_owned()));
        payload.insert("target".into(), Value::String(String::new()));
        payload.insert("messageId".into(), Value::String(msg_id.to_owned()));
        payload.insert("timestamp".into(), Value::String(raw_ts.to_owned()));
        let body = serde_json::to_string(&Value::Object(payload))?;
        let target = format!("/im/session/v1/recallGim?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn gim_reaction(
        &self,
        area_id: &str,
        channel_id: &str,
        msg_id: &str,
        emoji: &str,
        anchor: &str,
        add: bool,
        is_voice: bool,
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("a", area_id)
            .append_pair("c", channel_id)
            .finish();
        let mut payload = serde_json::Map::new();
        if is_voice {
            payload.insert("channelType".into(), Value::String("VOICE".into()));
        }
        payload.insert("messageId".into(), Value::String(msg_id.to_owned()));
        payload.insert("emoji".into(), Value::String(emoji.to_owned()));
        payload.insert(
            "type".into(),
            Value::String(if add { "REPLY" } else { "WITHDRAWN" }.into()),
        );
        payload.insert("channel".into(), Value::String(channel_id.to_owned()));
        payload.insert("area".into(), Value::String(area_id.to_owned()));
        payload.insert("target".into(), Value::String(String::new()));
        payload.insert("anchor".into(), Value::String(anchor.to_owned()));
        let body = serde_json::to_string(&Value::Object(payload))?;
        let target = format!("/im/session/v1/gimReaction?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    pub(crate) async fn save_read_status(
        &self,
        area_id: &str,
        channel_id: &str,
        person_uid: &str,
        msg_id: &str,
    ) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({
            "area": area_id,
            "status": [{
                "person": person_uid,
                "channel": channel_id,
                "messageId": msg_id
            }]
        }))?;
        self.send_json(Method::POST, "/im/session/v1/saveReadStatus", Some(&body))
            .await
    }

    pub(crate) async fn dm_sessions(&self) -> AppResult<Value> {
        self.send_json(Method::POST, "/im/session/v1/sessions", Some("{}"))
            .await
    }

    pub(crate) async fn open_dm(&self, target_uid: &str) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("target", target_uid)
            .finish();
        let target = format!("/client/v1/chat/v1/to?{query}");
        let body = serde_json::to_string(&json!({ "target": target_uid }))?;
        self.send_json(Method::PATCH, &target, Some(&body)).await
    }

    pub(crate) async fn send_im_message(
        &self,
        session_id: &str,
        target_uid: &str,
        content: &str,
        reference_msg_id: Option<&str>,
        attachments: &[Value],
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("c", session_id)
            .finish();
        let ts = now_micros_str();
        let body = serde_json::to_string(&json!({
            "message": {
                "area": "",
                "channel": session_id,
                "target": target_uid,
                "clientMessageId": ts,
                "timestamp": ts,
                "isMentionAll": false,
                "mentionList": [],
                "styleTags": [],
                "referenceMessageId": reference_msg_id.filter(|s| !s.is_empty()),
                "animated": false,
                "displayName": "",
                "duration": 0,
                "content": content,
                "attachments": attachments
            }
        }))?;
        let target = format!("/im/session/v2/sendImMessage?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    pub(crate) async fn edit_im_message(
        &self,
        session_id: &str,
        target_uid: &str,
        msg_id: &str,
        raw_ts: &str,
        text: &str,
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("c", session_id)
            .finish();
        let body = build_edit_payload("", session_id, target_uid, msg_id, raw_ts, text, false)?;
        let target = format!("/im/session/v1/editImMessage?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    pub(crate) async fn recall_im(
        &self,
        session_id: &str,
        target_uid: &str,
        msg_id: &str,
        raw_ts: &str,
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("area", "")
            .append_pair("channel", session_id)
            .append_pair("messageId", msg_id)
            .append_pair("timestamp", raw_ts)
            .append_pair("target", target_uid)
            .finish();
        let body = serde_json::to_string(&json!({
            "area": "",
            "channel": session_id,
            "messageId": msg_id,
            "timestamp": raw_ts,
            "target": target_uid
        }))?;
        let target = format!("/im/session/v1/recallIm?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn im_reaction(
        &self,
        session_id: &str,
        target_uid: &str,
        anchor_uid: &str,
        msg_id: &str,
        emoji: &str,
        add: bool,
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("c", session_id)
            .finish();
        let body = serde_json::to_string(&json!({
            "messageId": msg_id,
            "emoji": emoji,
            "type": if add { "REPLY" } else { "WITHDRAWN" },
            "channel": session_id,
            "area": "",
            "target": target_uid,
            "anchor": anchor_uid
        }))?;
        let target = format!("/im/session/v1/imReaction?{query}");
        self.send_json(Method::POST, &target, Some(&body)).await
    }

    pub(crate) async fn signed_upload_url(&self, upload_type: &str, ext: &str) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({
            "type": upload_type,
            "ext": ext
        }))?;
        self.send_json(Method::PUT, "/rtc/v1/cos/v1/signedUploadUrl", Some(&body))
            .await
    }

    pub(crate) async fn upload_cos_image(
        &self,
        file_name: String,
        bytes: Vec<u8>,
        progress: impl Fn(u64, u64) + Send + Sync + 'static,
    ) -> AppResult<Asset> {
        if bytes.is_empty() {
            return Err(AppError::Other("不能上传空文件".into()));
        }
        let (width, height) = image_dimensions(&bytes)
            .ok_or_else(|| AppError::Other("OOPZ 仅支持上传图片".into()))?;
        let ext = image_ext(&file_name, &bytes)
            .ok_or_else(|| AppError::Other("OOPZ 仅支持上传图片".into()))?;
        let mime = match ext.as_str() {
            "png" => "image/png",
            "gif" => "image/gif",
            "webp" => "image/webp",
            "bmp" => "image/bmp",
            _ => "image/jpeg",
        };
        let signed = self.signed_upload_url("IMAGE", &format!(".{ext}")).await?;
        let signed_url = value_string(signed.get("signedUrl"));
        let url = value_string(signed.get("url"));
        let file_key = value_string(signed.get("file"));
        if signed_url.is_empty() || !url.starts_with("https://") || file_key.is_empty() {
            return Err(AppError::Format("上传凭证缺少地址信息".into()));
        }
        let auth = value_string(signed.get("auth"));
        let total = u64::try_from(bytes.len()).unwrap_or(0);
        let hash = hex_md5(&bytes);
        let mut req = self
            .http
            .put(&signed_url)
            .header(header::CONTENT_TYPE, mime)
            .header(header::CONTENT_LENGTH, total);
        if !auth.is_empty() {
            req = req.header(header::AUTHORIZATION, header_val(&auth, "上传授权")?);
        }
        let resp = req.body(bytes).send().await?;
        if !resp.status().is_success() {
            return Err(AppError::Other(format!(
                "上传图片失败：HTTP {}",
                resp.status().as_u16()
            )));
        }
        progress(total, total);
        Ok(Asset {
            url,
            width: Some(width),
            height: Some(height),
            file_key: Some(file_key),
            file_size: Some(total),
            hash: Some(hash),
            display_name: Some(file_name),
            animated: Some(ext == "gif"),
            attachment_type: Some("IMAGE".into()),
        })
    }

    #[cfg(windows)]
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn enter_channel(
        &self,
        kind: &str,
        area_id: &str,
        channel_id: &str,
        from_channel: &str,
        from_area: &str,
        password: &str,
        pid: &str,
    ) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({
            "type": kind,
            "area": area_id,
            "channel": channel_id,
            "fromChannel": from_channel,
            "fromArea": from_area,
            "password": password,
            "sign": 1,
            "pid": pid
        }))?;
        self.send_json(Method::POST, "/area/v2/channel/enter", Some(&body))
            .await
    }

    pub(crate) async fn remove_from_channel(
        &self,
        area_id: &str,
        channel_id: &str,
        target_uid: &str,
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("area", area_id)
            .append_pair("channel", channel_id)
            .append_pair("target", target_uid)
            .finish();
        let target = format!("/client/v1/area/v1/member/v1/removeFromChannel?{query}");
        self.send_json(Method::DELETE, &target, None).await
    }

    pub(crate) async fn drag_into(
        &self,
        area_id: &str,
        from_channel: &str,
        to_channel: &str,
        target_uid: &str,
    ) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({
            "area": area_id,
            "channel": from_channel,
            "toChannel": to_channel,
            "target": target_uid
        }))?;
        self.send_json(
            Method::PUT,
            "/client/v1/area/v1/member/v1/dragInto",
            Some(&body),
        )
        .await
    }

    pub(crate) async fn disable_voice_selector(&self) -> AppResult<Value> {
        self.send_json(
            Method::GET,
            "/client/v1/list/v1/area/v1/disableVoiceSelector",
            None,
        )
        .await
    }

    pub(crate) async fn disable_voice(
        &self,
        area_id: &str,
        target_uid: &str,
        interval_id: &str,
    ) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("area", area_id)
            .append_pair("target", target_uid)
            .append_pair("intervalId", interval_id)
            .finish();
        let target = format!("/client/v1/area/v1/member/v1/disableVoice?{query}");
        let body = serde_json::to_string(&json!({
            "area": area_id,
            "target": target_uid,
            "intervalId": interval_id
        }))?;
        self.send_json(Method::PATCH, &target, Some(&body)).await
    }

    pub(crate) async fn recover_voice(&self, area_id: &str, target_uid: &str) -> AppResult<Value> {
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("area", area_id)
            .append_pair("target", target_uid)
            .finish();
        let target = format!("/client/v1/area/v1/member/v1/recoverVoice?{query}");
        let body = serde_json::to_string(&json!({
            "area": area_id,
            "target": target_uid
        }))?;
        self.send_json(Method::PATCH, &target, Some(&body)).await
    }

    #[cfg(windows)]
    pub(crate) async fn screen_sharing_sign(
        &self,
        opt_type: &str,
        channel_id: &str,
        dimensions: u32,
        framerate: u32,
        pid: &str,
        anchor: Option<&str>,
    ) -> AppResult<Value> {
        let query = {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            ser.append_pair("optType", opt_type)
                .append_pair("channel", channel_id)
                .append_pair("dimensions", &dimensions.to_string())
                .append_pair("framerate", &framerate.to_string())
                .append_pair("pid", pid);
            if let Some(a) = anchor.filter(|s| !s.is_empty()) {
                ser.append_pair("anchor", a);
            }
            ser.finish()
        };
        let target = format!("/screenSharing/v2/sign?{query}");
        self.send_json(Method::GET, &target, None).await
    }

    #[cfg(windows)]
    pub(crate) async fn screen_sharing_state_save(
        &self,
        area_id: &str,
        channel_id: &str,
        state: &str,
        framerate: u32,
        dimensions: &str,
    ) -> AppResult<Value> {
        let body = serde_json::to_string(&json!({
            "area": area_id,
            "channel": channel_id,
            "state": state,
            "framerate": framerate.to_string(),
            "dimensions": dimensions
        }))?;
        self.send_json(Method::POST, "/screenSharing/v1/stateSave", Some(&body))
            .await
    }

    fn login_payload(
        &self,
        code: &str,
        login_type: &str,
        phone: &str,
        country_code: &str,
    ) -> AppResult<String> {
        Ok(serde_json::to_string(&LoginBody {
            auto: true,
            code,
            login_type,
            phone,
            country_code,
            auto_register: false,
            yunhai_token: "",
            device_id: &self.device_id,
            device_ram: "TBD",
            device_processor: "0",
            logged_in: &self.device_id,
            os_edition: "web",
            os_version: "web/_BrowserName.chrome",
            resolution: "TBD",
            graphics: "TBD",
            client_version: CLIENT_VERSION,
        })?)
    }

    async fn send_json(
        &self,
        method: Method,
        target: &str,
        body: Option<&str>,
    ) -> AppResult<Value> {
        let ts = now_millis();
        let body_text = body.unwrap_or("");
        let headers = self.build_headers(target, body_text, ts)?;
        let url = format!("{}{target}", self.base_url);
        let mut req = self.http.request(method, url).headers(headers);
        if let Some(b) = body {
            req = req.body(b.to_owned());
        }
        let resp = req.send().await?;
        Self::finish(resp).await
    }

    fn build_headers(&self, target: &str, body: &str, timestamp_ms: i64) -> AppResult<HeaderMap> {
        let sign = crypto::sign_request(target, body, timestamp_ms)?;
        let mut map = HeaderMap::new();
        map.insert(
            "Oopz-Request-Id",
            header_val(&crypto::new_uuid_v4(), "请求标识")?,
        );
        map.insert(
            "Oopz-Time",
            header_val(&timestamp_ms.to_string(), "时间戳")?,
        );
        map.insert(
            "Oopz-App-Version-Number",
            HeaderValue::from_static(APP_VERSION_NUMBER),
        );
        map.insert("Oopz-Device-Id", header_val(&self.device_id, "设备标识")?);
        map.insert("Oopz-Web", HeaderValue::from_static("true"));
        map.insert("Oopz-Platform", HeaderValue::from_static("windows"));
        map.insert("Oopz-Channel", HeaderValue::from_static("Web"));
        map.insert(header::ACCEPT, HeaderValue::from_static("*/*"));
        map.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json;charset=utf-8"),
        );
        if let Some((uid, signature)) = &self.auth {
            map.insert("Oopz-Person", header_val(uid, "用户标识")?);
            map.insert("Oopz-Signature", header_val(signature, "登录凭据")?);
        }
        map.insert("Oopz-Sign", header_val(&sign, "请求签名")?);
        Ok(map)
    }

    async fn finish(resp: reqwest::Response) -> AppResult<Value> {
        let status = resp.status();
        if status == StatusCode::UNAUTHORIZED {
            let body = resp.bytes().await.unwrap_or_default();
            let message = serde_json::from_slice::<Value>(&body)
                .ok()
                .and_then(|v| extract_message(&v))
                .unwrap_or_else(|| "凭据无效".into());
            return Err(AppError::Unauthorized(message));
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(AppError::RateLimited);
        }
        let err = resp.error_for_status_ref().err();
        let bytes = resp.bytes().await?;
        if let Some(http_err) = err {
            if let Ok(v) = serde_json::from_slice::<Value>(&bytes)
                && let Err(app_err) = unwrap_response(&v)
            {
                return Err(app_err);
            }
            return Err(AppError::Http(http_err));
        }
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        let v: Value = serde_json::from_slice(&bytes)?;
        unwrap_response(&v)
    }
}

fn build_edit_payload(
    area_id: &str,
    channel_id: &str,
    target_uid: &str,
    msg_id: &str,
    raw_ts: &str,
    text: &str,
    is_voice: bool,
) -> AppResult<String> {
    let mut map = serde_json::Map::new();
    map.insert("area".into(), Value::String(area_id.to_owned()));
    map.insert("channel".into(), Value::String(channel_id.to_owned()));
    map.insert("target".into(), Value::String(target_uid.to_owned()));
    map.insert("messageId".into(), Value::String(msg_id.to_owned()));
    map.insert("clientMessageId".into(), Value::String(now_micros_str()));
    map.insert("timestamp".into(), Value::String(raw_ts.to_owned()));
    map.insert("isMentionAll".into(), Value::Bool(false));
    map.insert("mentionList".into(), Value::Array(Vec::new()));
    map.insert("styleTags".into(), Value::Array(Vec::new()));
    map.insert("referenceMessageId".into(), Value::Null);
    map.insert("animated".into(), Value::Bool(false));
    map.insert("displayName".into(), Value::String(String::new()));
    map.insert("duration".into(), json!(0));
    map.insert("text".into(), Value::String(text.to_owned()));
    map.insert("attachments".into(), Value::Array(Vec::new()));
    map.insert("changeAttachments".into(), Value::Array(Vec::new()));
    if is_voice {
        map.insert("channelType".into(), Value::String("VOICE".into()));
    }
    Ok(serde_json::to_string(&Value::Object(map))?)
}

fn header_val(raw: &str, name: &str) -> AppResult<HeaderValue> {
    HeaderValue::from_str(raw).map_err(|_| AppError::Other(format!("{name}格式无效")))
}

fn now_millis() -> i64 {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    i64::try_from(millis).unwrap_or(i64::MAX)
}

#[must_use]
pub(crate) fn now_micros_str() -> String {
    let micros = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_micros());
    micros.to_string()
}

fn hex_md5(bytes: &[u8]) -> String {
    Md5::digest(bytes)
        .iter()
        .fold(String::with_capacity(32), |mut acc, b| {
            use std::fmt::Write;
            let _ = write!(acc, "{b:02x}");
            acc
        })
}

fn image_ext(file_name: &str, bytes: &[u8]) -> Option<String> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("png".into());
    }
    if bytes.starts_with(b"\xff\xd8\xff") {
        return Some("jpg".into());
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("gif".into());
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("webp".into());
    }
    if bytes.starts_with(b"BM") && bytes.len() >= 26 {
        return Some("bmp".into());
    }
    let ext = file_name.rsplit('.').next()?.to_ascii_lowercase();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" => Some(ext),
        _ => None,
    }
}

#[must_use]
pub(crate) fn image_dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        return (w > 0 && h > 0).then_some((w, h));
    }
    if bytes.len() >= 10 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        let w = u32::from(u16::from_le_bytes([bytes[6], bytes[7]]));
        let h = u32::from(u16::from_le_bytes([bytes[8], bytes[9]]));
        return (w > 0 && h > 0).then_some((w, h));
    }
    if bytes.starts_with(b"\xff\xd8") {
        let mut i = 2;
        while i + 4 <= bytes.len() {
            if bytes[i] != 0xff {
                i += 1;
                continue;
            }
            while i < bytes.len() && bytes[i] == 0xff {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            if matches!(marker, 0xd8 | 0xd9 | 0x01 | 0xd0..=0xd7) {
                continue;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let len = usize::from(u16::from_be_bytes([bytes[i], bytes[i + 1]]));
            if len < 2 || i + len > bytes.len() {
                break;
            }
            if matches!(
                marker,
                0xc0 | 0xc1
                    | 0xc2
                    | 0xc3
                    | 0xc5
                    | 0xc6
                    | 0xc7
                    | 0xc9
                    | 0xca
                    | 0xcb
                    | 0xcd
                    | 0xce
                    | 0xcf
            ) && len >= 7
            {
                let h = u32::from(u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]));
                let w = u32::from(u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]));
                return (w > 0 && h > 0).then_some((w, h));
            }
            i += len;
        }
    }
    if bytes.len() >= 30 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        match &bytes[12..16] {
            b"VP8X" if bytes.len() >= 30 => {
                let w = 1 + u32::from_le_bytes([bytes[24], bytes[25], bytes[26], 0]);
                let h = 1 + u32::from_le_bytes([bytes[27], bytes[28], bytes[29], 0]);
                return Some((w, h));
            }
            b"VP8 " if bytes.len() >= 30 => {
                let w = u32::from(u16::from_le_bytes([bytes[26], bytes[27]]) & 0x3fff);
                let h = u32::from(u16::from_le_bytes([bytes[28], bytes[29]]) & 0x3fff);
                return (w > 0 && h > 0).then_some((w, h));
            }
            b"VP8L" if bytes.len() >= 25 => {
                let b = u32::from_le_bytes([bytes[21], bytes[22], bytes[23], bytes[24]]);
                let w = (b & 0x3fff) + 1;
                let h = ((b >> 14) & 0x3fff) + 1;
                return Some((w, h));
            }
            _ => {}
        }
    }
    if bytes.len() >= 26 && bytes.starts_with(b"BM") {
        let w = i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]);
        let h = i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).saturating_abs();
        if w > 0 && h > 0 {
            return Some((w.cast_unsigned(), h.cast_unsigned()));
        }
    }
    None
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RtcBinding {
    pub(crate) app_id: String,
    pub(crate) issued_at: u32,
    pub(crate) expires_in: u32,
    pub(crate) channel: String,
    pub(crate) uid: String,
}

#[cfg(any(windows, test))]
pub(crate) fn parse_rtc_binding(token: &str) -> AppResult<RtcBinding> {
    let encoded = token
        .strip_prefix("007")
        .ok_or_else(|| AppError::Format("RTC 令牌格式无效".into()))?;
    let compressed = B64
        .decode(encoded)
        .map_err(|_| AppError::Format("RTC 令牌解码失败".into()))?;
    let mut decoder = ZlibDecoder::new(compressed.as_slice());
    let mut buf = Vec::new();
    decoder
        .read_to_end(&mut buf)
        .map_err(|_| AppError::Format("RTC 令牌解压失败".into()))?;
    let mut off = 0usize;
    let read_u16 = |off: &mut usize| -> AppResult<u16> {
        let end = off
            .checked_add(2)
            .filter(|&e| e <= buf.len())
            .ok_or_else(|| AppError::Format("RTC 令牌数据截断".into()))?;
        let v = u16::from_le_bytes([buf[*off], buf[*off + 1]]);
        *off = end;
        Ok(v)
    };
    let read_u32 = |off: &mut usize| -> AppResult<u32> {
        let end = off
            .checked_add(4)
            .filter(|&e| e <= buf.len())
            .ok_or_else(|| AppError::Format("RTC 令牌数据截断".into()))?;
        let v = u32::from_le_bytes([buf[*off], buf[*off + 1], buf[*off + 2], buf[*off + 3]]);
        *off = end;
        Ok(v)
    };
    let read_str = |off: &mut usize| -> AppResult<String> {
        let len = usize::from(read_u16(off)?);
        let end = off
            .checked_add(len)
            .filter(|&e| e <= buf.len())
            .ok_or_else(|| AppError::Format("RTC 令牌字符串越界".into()))?;
        let s = String::from_utf8(buf[*off..end].to_vec())
            .map_err(|_| AppError::Format("RTC 令牌字符无效".into()))?;
        *off = end;
        Ok(s)
    };
    read_u16(&mut off).and_then(|len| {
        let end = off
            .checked_add(usize::from(len))
            .filter(|&e| e <= buf.len())
            .ok_or_else(|| AppError::Format("RTC 令牌签名越界".into()))?;
        off = end;
        Ok(())
    })?;
    let app_id = read_str(&mut off)?;
    let issued_at = read_u32(&mut off)?;
    let expires_in = read_u32(&mut off)?;
    let _salt = read_u32(&mut off)?;
    let count = read_u16(&mut off)?;
    let mut channel = String::new();
    let mut uid = String::new();
    for _ in 0..count {
        let kind = read_u16(&mut off)?;
        let priv_count = read_u16(&mut off)?;
        for _ in 0..priv_count {
            let _k = read_u16(&mut off)?;
            let _v = read_u32(&mut off)?;
        }
        if kind != 1 {
            return Err(AppError::Format("不支持的 RTC 服务类型".into()));
        }
        let ch = read_str(&mut off)?;
        let u = read_str(&mut off)?;
        if channel.is_empty() {
            channel = ch;
            uid = u;
        }
    }
    if off != buf.len() || app_id.is_empty() {
        return Err(AppError::Format("RTC 令牌格式异常".into()));
    }
    Ok(RtcBinding {
        app_id,
        issued_at,
        expires_in,
        channel,
        uid,
    })
}

fn value_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn extract_message(v: &Value) -> Option<String> {
    for key in ["message", "error"] {
        if let Some(s) = v.get(key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() && trimmed != "null" {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

fn is_unauthenticated_code(code: Option<&Value>) -> bool {
    match code {
        Some(Value::Number(n)) => n.as_i64().is_some_and(|c| matches!(c, 401 | 40100 | 40101)),
        Some(Value::String(s)) => {
            let u = s.trim().to_ascii_uppercase();
            matches!(
                u.as_str(),
                "401"
                    | "40100"
                    | "40101"
                    | "UNAUTHORIZED"
                    | "UNAUTHENTICATED"
                    | "TOKEN_EXPIRED"
                    | "INVALID_TOKEN"
            )
        }
        _ => false,
    }
}

fn parse_numeric_code(code: Option<&Value>) -> i64 {
    match code {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(400),
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(400),
        _ => 400,
    }
}

fn unwrap_response(v: &Value) -> AppResult<Value> {
    let ok = v.get("status").and_then(Value::as_bool) == Some(true);
    let code_val = v.get("code");
    let code_ok = match code_val {
        None | Some(Value::Null) => true,
        Some(Value::String(s)) => s.is_empty() || s == "200" || s.starts_with("SCC."),
        Some(Value::Number(n)) => n.as_i64() == Some(200),
        _ => false,
    };
    if ok && code_ok {
        return Ok(v.get("data").cloned().unwrap_or(Value::Null));
    }
    if is_unauthenticated_code(code_val) {
        let message = extract_message(v).unwrap_or_else(|| "凭据无效".into());
        return Err(AppError::Unauthorized(message));
    }
    if v.get("data")
        .and_then(|d| d.get("type"))
        .and_then(Value::as_str)
        == Some("ERROR_RETRY_LIMIT")
    {
        return Err(AppError::RateLimited);
    }
    let raw_code_str = code_val.and_then(Value::as_str).unwrap_or("");
    let raw_msg = extract_message(v);
    let (mapped_code, mapped_msg) = match raw_code_str {
        "ERR.003.00011" => (40310, "需要频道密码".to_owned()),
        "ERR.003.00012" => (40310, "频道密码错误".to_owned()),
        "ERR.003.00013" => (40313, "语音频道人数已满".to_owned()),
        "ERR.010.00003" => (40303, "当前权益不支持该清晰度或帧率".to_owned()),
        "ERR.000.00004" => (403, raw_msg.unwrap_or_else(|| "没有操作权限".into())),
        "ERR.006.00009" => (40009, "OOPZ 暂不支持该文件类型".to_owned()),
        _ => (
            parse_numeric_code(code_val),
            raw_msg.unwrap_or_else(|| "请求失败".into()),
        ),
    };
    if mapped_code == 429 {
        return Err(AppError::RateLimited);
    }
    Err(AppError::Api {
        code: mapped_code,
        message: mapped_msg,
    })
}

fn parse_login_response(data: &Value) -> AppResult<OopzLoginResult> {
    if data.get("status").and_then(Value::as_str) == Some("DISABLED") {
        return Err(AppError::Unauthorized("账号已被禁用".into()));
    }
    let uid = value_string(data.get("uid"));
    let signature = value_string(data.get("signature"));
    if uid.is_empty() || signature.is_empty() {
        return Err(AppError::Format("登录响应缺少凭据".into()));
    }
    let signature_near_expired = value_string(data.get("signatureNearExpired"));
    Ok(OopzLoginResult {
        uid,
        signature,
        signature_near_expired,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn host_allowlist_accepts_only_known_oopz_gateways() {
        assert_eq!(allowed_host("gateway.oopz.cn"), Some("gateway.oopz.cn"));
        assert_eq!(allowed_host("gateway-n.oopz.cn"), Some("gateway-n.oopz.cn"));
        assert_eq!(allowed_host("evil.example"), None);
        assert!(OopzApi::new_anon(Some("evil.example"), "dev-1".into()).is_err());
        assert!(OopzApi::new_anon(Some("gateway-n.oopz.cn"), "dev-1".into()).is_ok());
    }

    #[test]
    fn error_mapping_handles_unauthorized_and_rate_limit() {
        let u1 = unwrap_response(&serde_json::json!({
            "status": false,
            "code": "401",
            "message": "登录已过期"
        }))
        .unwrap_err();
        assert!(matches!(u1, AppError::Unauthorized(ref m) if m == "登录已过期"));

        let u2 = unwrap_response(&serde_json::json!({
            "status": false,
            "code": "UNAUTHORIZED",
            "error": "invalid"
        }))
        .unwrap_err();
        assert!(matches!(u2, AppError::Unauthorized(_)));

        let r = unwrap_response(&serde_json::json!({
            "status": false,
            "code": "400",
            "data": { "type": "ERROR_RETRY_LIMIT" },
            "message": "too many"
        }))
        .unwrap_err();
        assert!(matches!(r, AppError::RateLimited));

        let biz = unwrap_response(&serde_json::json!({
            "status": false,
            "code": "1002",
            "message": "验证码错误"
        }))
        .unwrap_err();
        assert!(
            matches!(biz, AppError::Api { code: 1002, ref message } if message == "验证码错误")
        );

        let disabled = parse_login_response(&serde_json::json!({
            "status": "DISABLED"
        }))
        .err()
        .unwrap();
        assert!(matches!(disabled, AppError::Unauthorized(ref m) if m == "账号已被禁用"));
    }

    #[tokio::test]
    async fn signed_headers_and_http_status_mapping_work() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            for resp_line in [
                (
                    "HTTP/1.1 200 OK",
                    r#"{"status":true,"code":"200","data":{"checkResult":1}}"#,
                ),
                (
                    "HTTP/1.1 200 OK",
                    r#"{"status":true,"code":"200","data":{"checkResult":0}}"#,
                ),
                ("HTTP/1.1 401 Unauthorized", "{}"),
                (
                    "HTTP/1.1 429 Too Many Requests",
                    r#"{"status":false,"code":"429","message":"busy"}"#,
                ),
                (
                    "HTTP/1.1 500 Internal Server Error",
                    r#"{"status":false,"code":"500","message":"server error"}"#,
                ),
            ] {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 4096];
                let n = sock.read(&mut buf).await.unwrap();
                let raw = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
                assert!(raw.contains("oopz-request-id:"), "{raw}");
                assert!(raw.contains("oopz-time:"), "{raw}");
                assert!(raw.contains("oopz-app-version-number: 91507"), "{raw}");
                assert!(raw.contains("oopz-device-id: dev-abc"), "{raw}");
                assert!(raw.contains("oopz-web: true"), "{raw}");
                assert!(raw.contains("oopz-platform: windows"), "{raw}");
                assert!(raw.contains("oopz-channel: web"), "{raw}");
                assert!(raw.contains("oopz-person: uid-1"), "{raw}");
                assert!(raw.contains("oopz-signature: sig-1"), "{raw}");
                assert!(raw.contains("oopz-sign:"), "{raw}");
                let body = resp_line.1;
                let resp = format!(
                    "{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_line.0,
                    body.len(),
                    body
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });

        let api = OopzApi::with_base_url_for_test(
            format!("http://{addr}"),
            "dev-abc".into(),
            Some(("uid-1".into(), "sig-1".into())),
        )
        .unwrap();
        api.login_check().await.unwrap();
        assert!(matches!(
            api.login_check().await,
            Err(AppError::Unauthorized(ref m)) if m == "会话已过期"
        ));
        assert!(matches!(
            api.login_check().await,
            Err(AppError::Unauthorized(ref m)) if m == "凭据无效"
        ));
        assert!(matches!(
            api.login_check().await,
            Err(AppError::RateLimited)
        ));
        assert!(matches!(
            api.login_check().await,
            Err(AppError::Api { code: 500, ref message }) if message == "server error"
        ));
    }

    #[test]
    fn parses_scc_and_oopz_business_codes() {
        let scc = unwrap_response(&serde_json::json!({
            "status": true,
            "code": "SCC.000.00001",
            "data": {"ok": true}
        }))
        .unwrap();
        assert_eq!(scc["ok"], true);

        let pw = unwrap_response(&serde_json::json!({
            "status": false,
            "code": "ERR.003.00011",
            "message": ""
        }))
        .unwrap_err();
        assert!(matches!(pw, AppError::Api { code: 40310, .. }));

        let tier = unwrap_response(&serde_json::json!({
            "status": false,
            "code": "ERR.010.00003",
            "message": ""
        }))
        .unwrap_err();
        assert!(matches!(tier, AppError::Api { code: 40303, .. }));
    }

    #[test]
    fn detects_image_dimensions_and_rejects_plain_text() {
        let mut png = Vec::from(&b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"[..]);
        png.extend_from_slice(&1280u32.to_be_bytes());
        png.extend_from_slice(&720u32.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        assert_eq!(image_dimensions(&png), Some((1280, 720)));

        let gif = b"GIF89a\x20\x03\x58\x02";
        assert_eq!(image_dimensions(gif), Some((800, 600)));

        assert_eq!(image_dimensions(b"hello world plain text"), None);
    }

    #[test]
    fn parses_agora_007_token_app_id_and_channel() {
        let token = "007eJwAhQB6/yAA8BjBcQi64IYb8KQ0tOH2m0N5L8VMJgXqYEmI8AJ5ZYIgADM1OGVlYmNlYWRiOTRjMmE5ZmQ5MWVjZDdiMzQxNjAywK76aoDeKABZtbUFAQABAAEAAQCAUQEAHAAwMUo1RlczS0pRS0dTU1BCNjQySlBFUEVZWV9hCQA4NzEzNTUyMTEDANvVKo4=";
        let parsed = parse_rtc_binding(token).unwrap();
        assert_eq!(parsed.app_id, "358eebceadb94c2a9fd91ecd7b341602");
        assert_eq!(parsed.channel, "01J5FW3KJQKGSSPB642JPEPEYY_a");
        assert_eq!(parsed.uid, "871355211");
    }

    async fn read_test_http_request(sock: &mut tokio::net::TcpStream) -> (String, Value) {
        let mut buf = Vec::new();
        let mut tmp = [0u8; 4096];
        let header_end = loop {
            let n = sock.read(&mut tmp).await.unwrap();
            if n == 0 {
                break buf.len();
            }
            buf.extend_from_slice(&tmp[..n]);
            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break pos + 4;
            }
        };
        let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
        let path = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .unwrap_or("")
            .to_owned();
        let content_len = head
            .lines()
            .find_map(|l| {
                let (k, v) = l.split_once(':')?;
                k.eq_ignore_ascii_case("content-length")
                    .then(|| v.trim().parse::<usize>().ok())
                    .flatten()
            })
            .unwrap_or(0);
        while buf.len() < header_end + content_len {
            let n = sock.read(&mut tmp).await.unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&tmp[..n]);
        }
        let body_json: Value =
            serde_json::from_slice(&buf[header_end..header_end + content_len]).unwrap();
        (path, body_json)
    }

    #[tokio::test]
    async fn edit_recall_and_reaction_use_flat_payloads_and_voice_channel_type() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, Value)>::new()));
        let sink = captured.clone();
        let server = tokio::spawn(async move {
            for _ in 0..7 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let (path, body_json) = read_test_http_request(&mut sock).await;
                sink.lock().unwrap().push((path, body_json));
                let ok_body = r#"{"status":true,"code":"200","data":{}}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    ok_body.len(),
                    ok_body
                );
                sock.write_all(resp.as_bytes()).await.unwrap();
            }
        });

        let api = OopzApi::with_base_url_for_test(
            format!("http://{addr}"),
            "dev-abc".into(),
            Some(("uid-1".into(), "sig-1".into())),
        )
        .unwrap();
        api.edit_gim_message("a1", "c1", "m1", "100", "next", false)
            .await
            .unwrap();
        api.edit_gim_message("a1", "v1", "m2", "101", "next-v", true)
            .await
            .unwrap();
        api.edit_im_message("s1", "u2", "m3", "102", "next-dm")
            .await
            .unwrap();
        api.recall_gim("a1", "c1", "m1", "100", false)
            .await
            .unwrap();
        api.recall_gim("a1", "v1", "m2", "101", true).await.unwrap();
        api.gim_reaction("a1", "c1", "m1", "👍", "u1", true, false)
            .await
            .unwrap();
        api.gim_reaction("a1", "v1", "m2", "👍", "u1", true, true)
            .await
            .unwrap();
        server.await.unwrap();

        let items = captured.lock().unwrap();
        assert_eq!(items.len(), 7);

        let (p0, b0) = &items[0];
        assert_eq!(p0, "/im/session/v1/editGimMessage?a=a1&c=c1");
        assert!(b0.get("message").is_none());
        assert!(b0.get("channelType").is_none());
        assert_eq!(b0["text"], "next");
        assert_eq!(b0["messageId"], "m1");
        assert!(
            b0["clientMessageId"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
        );
        assert_eq!(b0["attachments"], json!([]));

        let (p1, b1) = &items[1];
        assert_eq!(p1, "/im/session/v1/editGimMessage?a=a1&c=v1");
        assert!(b1.get("message").is_none());
        assert_eq!(b1["channelType"], "VOICE");
        assert_eq!(b1["text"], "next-v");
        assert!(
            b1["clientMessageId"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
        );
        assert_eq!(b1["attachments"], json!([]));

        let (p2, b2) = &items[2];
        assert_eq!(p2, "/im/session/v1/editImMessage?c=s1");
        assert!(b2.get("message").is_none());
        assert!(b2.get("channelType").is_none());
        assert_eq!(b2["target"], "u2");
        assert_eq!(b2["text"], "next-dm");
        assert!(
            b2["clientMessageId"]
                .as_str()
                .is_some_and(|s| !s.is_empty())
        );
        assert_eq!(b2["attachments"], json!([]));

        let (p3, b3) = &items[3];
        assert!(!p3.contains("channelType=VOICE"));
        assert!(b3.get("channelType").is_none());

        let (p4, b4) = &items[4];
        assert!(p4.starts_with("/im/session/v1/recallGim?"));
        assert!(p4.contains("channelType=VOICE"));
        assert_eq!(b4["channelType"], "VOICE");

        let (p5, b5) = &items[5];
        assert_eq!(p5, "/im/session/v1/gimReaction?a=a1&c=c1");
        assert!(b5.get("channelType").is_none());

        let (p6, b6) = &items[6];
        assert_eq!(p6, "/im/session/v1/gimReaction?a=a1&c=v1");
        assert_eq!(b6["channelType"], "VOICE");
    }
}
