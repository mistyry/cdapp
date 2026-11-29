mod area;
#[cfg(test)]
mod area_tests;
mod auth;
mod channel;
mod channel_members;
mod channel_setting;
#[cfg(test)]
mod channel_tests;
mod cos;
mod im;
mod message;
#[cfg(test)]
mod tests;
mod user;
mod voice;

pub use self::channel::{OopzChannelCreateReq, OopzChannelDragGroup};
pub(crate) use self::channel::{find_system_group_id, find_system_group_id_in_slice};
pub use self::channel_setting::{OopzChannelSetting, OopzChannelSettingEdit, OopzMemberItem};

use std::sync::OnceLock;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::{self, HeaderMap, HeaderValue};
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::crypto;
use crate::error::{AppError, AppResult};

pub(crate) use self::message::parse_official_stickers;
#[cfg(any(windows, test))]
pub(crate) use self::voice::parse_rtc_binding;

#[cfg(any(windows, test))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RtcBinding {
    pub(crate) app_id: String,
    pub(crate) issued_at: u32,
    pub(crate) expires_in: u32,
    pub(crate) channel: String,
    pub(crate) uid: String,
}

pub(crate) const DEFAULT_HOST: &str = "gateway.oopz.cn";
const ALLOWED_HOSTS: &[&str] = &["gateway.oopz.cn", "gateway-n.oopz.cn"];
pub(super) const APP_VERSION_NUMBER: &str = "91507";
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

static SHARED_HTTP: OnceLock<reqwest::Client> = OnceLock::new();

fn shared_client() -> AppResult<reqwest::Client> {
    if let Some(client) = SHARED_HTTP.get() {
        return Ok(client.clone());
    }
    let built = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    Ok(SHARED_HTTP.get_or_init(|| built).clone())
}

#[derive(Clone)]
pub(crate) struct OopzApi {
    http: reqwest::Client,
    base_url: String,
    device_id: String,
    auth: Option<(String, String)>,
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
        Ok(Self {
            http: shared_client()?,
            base_url,
            device_id,
            auth,
        })
    }

    #[must_use]
    pub(crate) fn auth(&self) -> Option<(&str, &str)> {
        self.auth.as_ref().map(|(u, s)| (u.as_str(), s.as_str()))
    }

    #[must_use]
    pub(crate) fn device_id(&self) -> &str {
        &self.device_id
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
        Some(Value::String(s)) => {
            s.is_empty() || s == "200" || s.starts_with("SCC.") || s == "ERR.000.00018"
        }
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
        "ERR.003.00001" => (403, raw_msg.unwrap_or_else(|| "没有权限进入该频道".into())),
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
