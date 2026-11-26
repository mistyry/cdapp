use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;

use crate::error::{AppError, AppResult};

const WS_VERSION: &str = "91507";

#[derive(Debug, Clone)]
pub(super) struct Frame {
    pub(super) event: i64,
    pub(super) body: Value,
}

pub(super) fn encode_frame(event: i64, body: &Value) -> AppResult<String> {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
        .to_string();
    let body_str = serde_json::to_string(body)?;
    Ok(serde_json::to_string(&json!({
        "time": time,
        "body": body_str,
        "event": event
    }))?)
}

pub(super) fn decode_frame(raw: &str) -> AppResult<Frame> {
    let v: Value = serde_json::from_str(raw)?;
    let event = v
        .get("event")
        .and_then(Value::as_i64)
        .ok_or_else(|| AppError::Format("网关帧缺少事件编号".into()))?;
    let body = match v.get("body") {
        Some(Value::String(s)) if !s.is_empty() => serde_json::from_str(s).unwrap_or(Value::Null),
        Some(other) => other.clone(),
        None => Value::Null,
    };
    Ok(Frame { event, body })
}

pub(super) fn decode_ws_message(msg: &Message) -> Option<Frame> {
    match msg {
        Message::Text(t) => decode_frame(t).ok(),
        Message::Binary(b) => std::str::from_utf8(b)
            .ok()
            .and_then(|s| decode_frame(s).ok()),
        _ => None,
    }
}

pub(super) fn build_ws_url(signature: &str, device_id: &str, reconnect: u32) -> String {
    let nonce = u32::from(rand::random::<u16>()) % 1000;
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("v", WS_VERSION)
        .append_pair("d", device_id)
        .append_pair("s", signature)
        .append_pair("p", "windows")
        .append_pair("w", "true")
        .append_pair("r", &reconnect.to_string())
        .append_pair("x", &nonce.to_string())
        .finish();
    format!("wss://ws.oopz.cn/?{query}")
}

pub(super) fn login_body(uid: &str, device_id: &str, signature: &str, reconnect: u32) -> Value {
    json!({
        "person": uid,
        "deviceId": device_id,
        "signature": signature,
        "deviceName": device_id,
        "platformName": "windows",
        "web": "true",
        "reconnect": reconnect
    })
}

pub(super) fn unwrap_nested(body: &Value) -> Value {
    match body.get("data") {
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or_else(|_| body.clone()),
        Some(Value::Object(_)) => body["data"].clone(),
        _ => body.clone(),
    }
}

pub(super) fn str_any(v: &Value, keys: &[&str]) -> String {
    for k in keys {
        match v.get(*k) {
            Some(Value::String(s)) if !s.is_empty() => return s.clone(),
            Some(Value::Number(n)) => return n.to_string(),
            _ => {}
        }
    }
    String::new()
}

pub(super) fn int_any(v: &Value, keys: &[&str]) -> i64 {
    for k in keys {
        match v.get(*k) {
            Some(Value::Number(n)) => {
                if let Some(i) = n.as_i64() {
                    return i;
                }
            }
            Some(Value::String(s)) => {
                if let Ok(i) = s.trim().parse::<i64>() {
                    return i;
                }
            }
            _ => {}
        }
    }
    0
}

pub(super) fn u64_any(v: &Value, keys: &[&str]) -> u64 {
    for k in keys {
        match v.get(*k) {
            Some(Value::Number(n)) => {
                if let Some(u) = n.as_u64() {
                    return u;
                }
            }
            Some(Value::String(s)) => {
                if let Ok(u) = s.trim().parse::<u64>() {
                    return u;
                }
            }
            _ => {}
        }
    }
    0
}

pub(crate) fn timestamp_to_ms(raw: &str) -> i64 {
    let parsed = raw.trim().parse::<i64>().unwrap_or(0);
    if parsed > 10_000_000_000_000 {
        parsed / 1000
    } else {
        parsed
    }
}

pub(super) fn parse_resolution_value(s: &str) -> u32 {
    let trimmed = s.trim();
    if let Some((_, h)) = trimmed.split_once('x').or_else(|| trimmed.split_once('X')) {
        return h.trim().parse::<u32>().unwrap_or(0);
    }
    let digits: String = trimmed.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<u32>().unwrap_or(0)
}

pub(super) fn parse_fps_value(s: &str) -> u32 {
    let digits: String = s.trim().chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<u32>().unwrap_or(0)
}
