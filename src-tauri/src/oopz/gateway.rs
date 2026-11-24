use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc, watch};
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

use super::api::OopzApi;
use super::cache::{CachedMessage, GatewaySubCmd, OopzCache, OopzVoiceBusEvent};
use crate::error::{AppError, AppResult};
use crate::platform::types::{GatewayEvent, ReadyKind};

const WS_VERSION: &str = "91507";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
const HEARTBEAT_EVERY: Duration = Duration::from_secs(10);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(10);
const MIN_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(60);

#[derive(Debug, Clone)]
pub(crate) struct Frame {
    pub(crate) event: i64,
    pub(crate) body: Value,
}

pub(crate) fn encode_frame(event: i64, body: &Value) -> AppResult<String> {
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

pub(crate) fn decode_frame(raw: &str) -> AppResult<Frame> {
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

fn build_ws_url(signature: &str, device_id: &str, reconnect: u32) -> String {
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

fn login_body(uid: &str, device_id: &str, signature: &str, reconnect: u32) -> Value {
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

fn stopped(stop: &watch::Receiver<bool>) -> bool {
    *stop.borrow()
}

async fn wait_stop(stop: &mut watch::Receiver<bool>) {
    while !*stop.borrow() {
        if stop.changed().await.is_err() {
            break;
        }
    }
}

pub(crate) fn spawn<F>(
    api: OopzApi,
    cache: OopzCache,
    stop: watch::Receiver<bool>,
    wake: Arc<Notify>,
    emit: F,
) where
    F: FnMut(GatewayEvent) + Send + 'static,
{
    tauri::async_runtime::spawn(run(api, cache, stop, wake, emit));
}

type WsStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

enum ConnectStep {
    Ready {
        ws: Box<WsStream>,
        uid: String,
        session_id: String,
    },
    Retry,
    Stop,
}

async fn fail_retry<F>(
    reason: String,
    attempt: &mut u32,
    stop: &mut watch::Receiver<bool>,
    wake: &Arc<Notify>,
    emit: &mut F,
) -> ConnectStep
where
    F: FnMut(GatewayEvent) + Send,
{
    *attempt += 1;
    let wait = backoff(*attempt);
    emit(GatewayEvent::Disconnected {
        reason,
        retry_in: wait,
    });
    if wait_retry(stop, wake, wait).await {
        ConnectStep::Stop
    } else {
        ConnectStep::Retry
    }
}

async fn connect_step<F>(
    api: &OopzApi,
    reconnect_flag: u32,
    attempt: &mut u32,
    stop: &mut watch::Receiver<bool>,
    wake: &Arc<Notify>,
    emit: &mut F,
) -> ConnectStep
where
    F: FnMut(GatewayEvent) + Send,
{
    let Some((uid, signature)) = api.auth().map(|(u, s)| (u.to_owned(), s.to_owned())) else {
        emit(GatewayEvent::Expired("登录凭据无效".into()));
        return ConnectStep::Stop;
    };
    let device_id = api.device_id().to_owned();
    let url = build_ws_url(&signature, &device_id, reconnect_flag);
    let mut req = match url.into_client_request() {
        Ok(r) => r,
        Err(e) => {
            emit(GatewayEvent::Expired(e.to_string()));
            return ConnectStep::Stop;
        }
    };
    req.headers_mut()
        .insert("Origin", HeaderValue::from_static("https://web.oopz.cn"));
    let connect = tokio::select! {
        r = timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(req)) => r,
        () = wait_stop(stop) => return ConnectStep::Stop,
    };
    let (mut ws, _) = match connect {
        Ok(Ok(pair)) => pair,
        Ok(Err(tokio_tungstenite::tungstenite::Error::Http(resp)))
            if matches!(resp.status().as_u16(), 401 | 403) =>
        {
            emit(GatewayEvent::Expired("会话已失效".into()));
            return ConnectStep::Stop;
        }
        Ok(Err(e)) => return fail_retry(e.to_string(), attempt, stop, wake, emit).await,
        Err(_) => return fail_retry("网关连接超时".into(), attempt, stop, wake, emit).await,
    };
    let login_msg = match encode_frame(
        253,
        &login_body(&uid, &device_id, &signature, reconnect_flag),
    ) {
        Ok(m) => m,
        Err(e) => {
            emit(GatewayEvent::Expired(e.to_string()));
            return ConnectStep::Stop;
        }
    };
    if ws.send(Message::text(login_msg)).await.is_err() {
        return fail_retry("发送网关登录失败".into(), attempt, stop, wake, emit).await;
    }
    let hello = tokio::select! {
        r = wait_hello(&mut ws) => r,
        () = wait_stop(stop) => return ConnectStep::Stop,
    };
    match hello {
        Ok(session_id) => ConnectStep::Ready {
            ws: Box::new(ws),
            uid,
            session_id,
        },
        Err(HelloErr::Unauthorized(msg)) => {
            emit(GatewayEvent::Expired(msg));
            ConnectStep::Stop
        }
        Err(HelloErr::Retry(reason)) => fail_retry(reason, attempt, stop, wake, emit).await,
    }
}

pub(crate) async fn run<F>(
    api: OopzApi,
    cache: OopzCache,
    mut stop: watch::Receiver<bool>,
    wake: Arc<Notify>,
    mut emit: F,
) where
    F: FnMut(GatewayEvent) + Send,
{
    let mut attempt = 0u32;
    let mut first_connect = true;
    while !stopped(&stop) {
        let reconnect_flag = u32::from(!first_connect);
        let (mut ws, uid, session_id) = match connect_step(
            &api,
            reconnect_flag,
            &mut attempt,
            &mut stop,
            &wake,
            &mut emit,
        )
        .await
        {
            ConnectStep::Ready {
                ws,
                uid,
                session_id,
            } => (ws, uid, session_id),
            ConnectStep::Retry => continue,
            ConnectStep::Stop => return,
        };

        attempt = 0;
        let kind = if first_connect {
            first_connect = false;
            ReadyKind::New
        } else {
            ReadyKind::Rebuilt
        };
        emit(GatewayEvent::Ready { session_id, kind });

        let (sub_tx, sub_rx) = mpsc::unbounded_channel();
        cache.set_gw_sub(Some(sub_tx));
        let reason = pump(&mut *ws, &uid, &cache, sub_rx, &mut stop, &mut emit).await;
        cache.set_gw_sub(None);
        let _ = (*ws).close(None).await;

        if stopped(&stop) {
            return;
        }
        attempt += 1;
        let wait = backoff(attempt);
        emit(GatewayEvent::Disconnected {
            reason,
            retry_in: wait,
        });
        if wait_retry(&mut stop, &wake, wait).await {
            return;
        }
    }
}

enum HelloErr {
    Unauthorized(String),
    Retry(String),
}

async fn wait_hello<S>(ws: &mut S) -> Result<String, HelloErr>
where
    S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let deadline = Instant::now() + HELLO_TIMEOUT;
    loop {
        let next = timeout(
            deadline.saturating_duration_since(Instant::now()),
            ws.next(),
        )
        .await
        .map_err(|_| HelloErr::Retry("等待网关握手超时".into()))?;
        match next {
            Some(Ok(msg)) => {
                if let Some(frame) = decode_ws_message(&msg)
                    && frame.event == 1
                {
                    let sid = frame
                        .body
                        .get("serverId")
                        .and_then(Value::as_str)
                        .unwrap_or("oopz")
                        .to_owned();
                    return Ok(sid);
                }
            }
            Some(Err(e)) => return Err(HelloErr::Retry(e.to_string())),
            None => return Err(HelloErr::Unauthorized("网关拒绝连接".into())),
        }
    }
}

async fn send_subscriptions<S>(ws: &mut S, uid: &str, cache: &OopzCache) -> Result<(), String>
where
    S: futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error> + Unpin,
{
    let areas = cache.areas();
    if !areas.is_empty()
        && let Ok(text) = encode_frame(249, &json!({ "areas": areas, "type": 1, "uid": uid }))
    {
        ws.send(Message::text(text))
            .await
            .map_err(|e| e.to_string())?;
    }
    let voice = cache.voice_channels();
    if !voice.is_empty()
        && let Ok(text) = encode_frame(250, &json!({ "channels": voice, "type": 1, "uid": uid }))
    {
        ws.send(Message::text(text))
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

async fn pump<S, F>(
    ws: &mut S,
    uid: &str,
    cache: &OopzCache,
    mut sub_rx: mpsc::UnboundedReceiver<GatewaySubCmd>,
    stop: &mut watch::Receiver<bool>,
    emit: &mut F,
) -> String
where
    S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>>
        + futures_util::Sink<Message, Error = tokio_tungstenite::tungstenite::Error>
        + Unpin,
    F: FnMut(GatewayEvent),
{
    if let Err(e) = send_subscriptions(ws, uid, cache).await {
        return e;
    }
    let mut next_ping = Instant::now() + HEARTBEAT_EVERY;
    let mut pong_due: Option<Instant> = None;
    let mut missed = 0u32;

    loop {
        let now = Instant::now();
        let next_tick = pong_due.map_or(next_ping, |p| p.min(next_ping));
        tokio::select! {
            () = wait_stop(stop) => return "已停止".into(),
            cmd = sub_rx.recv() => {
                if let Some(cmd) = cmd {
                    let msg = match cmd {
                        GatewaySubCmd::Areas(areas) if !areas.is_empty() => {
                            encode_frame(249, &json!({ "areas": areas, "type": 1, "uid": uid })).ok()
                        }
                        GatewaySubCmd::VoiceChannels(channels) if !channels.is_empty() => {
                            encode_frame(250, &json!({ "channels": channels, "type": 1, "uid": uid })).ok()
                        }
                        _ => None,
                    };
                    if let Some(m) = msg && let Err(e) = ws.send(Message::text(m)).await {
                        return e.to_string();
                    }
                }
            }
            () = sleep_until(next_tick) => {
                if let Some(due) = pong_due && now >= due {
                    missed += 1;
                    pong_due = None;
                    if missed >= 2 {
                        return "心跳超时".into();
                    }
                }
                if now >= next_ping {
                    if let Ok(ping) = encode_frame(254, &json!({ "person": uid })) {
                        if let Err(e) = ws.send(Message::text(ping)).await {
                            return e.to_string();
                        }
                        pong_due = Some(Instant::now() + HEARTBEAT_TIMEOUT);
                    }
                    next_ping = Instant::now() + HEARTBEAT_EVERY;
                }
            }
            frame = ws.next() => match frame {
                Some(Ok(Message::Ping(p))) => {
                    if let Err(e) = ws.send(Message::Pong(p)).await {
                        return e.to_string();
                    }
                }
                Some(Ok(Message::Close(c))) => {
                    return c.map_or_else(|| "连接已关闭".into(), |f| f.reason.to_string());
                }
                Some(Ok(msg)) => {
                    if let Some(f) = decode_ws_message(&msg) {
                        if f.event == 254 {
                            pong_due = None;
                            missed = 0;
                        } else {
                            for ev in handle_frame(&f, uid, cache) {
                                emit(ev);
                            }
                        }
                    }
                }
                Some(Err(e)) => return e.to_string(),
                None => return "连接已关闭".into(),
            }
        }
    }
}

fn decode_ws_message(msg: &Message) -> Option<Frame> {
    match msg {
        Message::Text(t) => decode_frame(t).ok(),
        Message::Binary(b) => std::str::from_utf8(b)
            .ok()
            .and_then(|s| decode_frame(s).ok()),
        _ => None,
    }
}

fn backoff(attempt: u32) -> Duration {
    let shift = attempt.saturating_sub(1).min(6);
    MIN_BACKOFF.saturating_mul(1u32 << shift).min(MAX_BACKOFF)
}

async fn wait_retry(stop: &mut watch::Receiver<bool>, wake: &Notify, wait: Duration) -> bool {
    tokio::select! {
        () = wait_stop(stop) => true,
        () = tokio::time::sleep(wait) => false,
        () = wake.notified() => false,
    }
}

fn unwrap_nested(body: &Value) -> Value {
    match body.get("data") {
        Some(Value::String(s)) => serde_json::from_str(s).unwrap_or_else(|_| body.clone()),
        Some(Value::Object(_)) => body["data"].clone(),
        _ => body.clone(),
    }
}

fn str_any(v: &Value, keys: &[&str]) -> String {
    for k in keys {
        match v.get(*k) {
            Some(Value::String(s)) if !s.is_empty() => return s.clone(),
            Some(Value::Number(n)) => return n.to_string(),
            _ => {}
        }
    }
    String::new()
}

pub(crate) fn timestamp_to_ms(raw: &str) -> i64 {
    let parsed = raw.trim().parse::<i64>().unwrap_or(0);
    if parsed > 10_000_000_000_000 {
        parsed / 1000
    } else {
        parsed
    }
}

fn parse_resolution_value(s: &str) -> u32 {
    let trimmed = s.trim();
    if let Some((_, h)) = trimmed.split_once('x').or_else(|| trimmed.split_once('X')) {
        return h.trim().parse::<u32>().unwrap_or(0);
    }
    let digits: String = trimmed.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<u32>().unwrap_or(0)
}

fn parse_fps_value(s: &str) -> u32 {
    let digits: String = s.trim().chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<u32>().unwrap_or(0)
}

fn attachment_summary(first_att: Option<&Value>, att_type: &str) -> Option<Value> {
    first_att.map(|a| {
        let url = str_any(a, &["url"]);
        let name = str_any(a, &["displayName", "name"]);
        let size = a.get("fileSize").and_then(Value::as_u64).unwrap_or(0);
        json!({
            "type": att_type.to_lowercase(),
            "url": url,
            "name": name,
            "size": size
        })
    })
}

fn is_image_marker_dims(dims: &str) -> bool {
    if dims.is_empty() {
        return true;
    }
    dims.strip_prefix('w')
        .and_then(|s| s.split_once('h'))
        .is_some_and(|(w, h)| {
            !w.is_empty()
                && !h.is_empty()
                && w.bytes().all(|b| b.is_ascii_digit())
                && h.bytes().all(|b| b.is_ascii_digit())
        })
}

pub(crate) fn has_oopz_image_marker(content: &str) -> bool {
    let mut rest = content.trim();
    if rest.is_empty() {
        return false;
    }
    while !rest.is_empty() {
        let Some(after_prefix) = rest.strip_prefix("![IMAGE") else {
            return false;
        };
        let Some((dims, after_open)) = after_prefix.split_once("](") else {
            return false;
        };
        if !is_image_marker_dims(dims) {
            return false;
        }
        let Some((key, tail)) = after_open.split_once(')') else {
            return false;
        };
        if key.is_empty() {
            return false;
        }
        rest = tail.trim_start();
    }
    true
}

pub(crate) fn is_oopz_image_message(raw: &Value) -> bool {
    let raw_type = str_any(raw, &["type"]);
    if raw_type.eq_ignore_ascii_case("IMAGE") {
        return true;
    }
    if !raw_type.is_empty() && !raw_type.eq_ignore_ascii_case("TEXT") {
        return false;
    }
    if raw.get("rawImage").is_some_and(Value::is_object) {
        return true;
    }
    if raw
        .get("attachments")
        .and_then(Value::as_array)
        .is_some_and(|atts| {
            atts.iter()
                .any(|a| str_any(a, &["attachmentType", "type"]).eq_ignore_ascii_case("IMAGE"))
        })
    {
        return true;
    }
    let content = raw
        .get("content")
        .and_then(Value::as_str)
        .or_else(|| raw.get("text").and_then(Value::as_str))
        .unwrap_or_default();
    has_oopz_image_marker(content)
}

pub(crate) fn resolve_dm_peer(person: &str, target: &str, self_uid: &str) -> String {
    if !self_uid.is_empty() && person == self_uid {
        target.to_owned()
    } else if !person.is_empty() && person != self_uid {
        person.to_owned()
    } else {
        target.to_owned()
    }
}

fn author_display(person: &str, cache: &OopzCache) -> (String, String) {
    let cached_person = cache.person(person);
    let author_name = cached_person.as_ref().map_or_else(
        || {
            if person.len() > 8 {
                person[..8].to_owned()
            } else {
                person.to_owned()
            }
        },
        |p| p.name.clone(),
    );
    let author_avatar = cached_person.map(|p| p.avatar).unwrap_or_default();
    (author_name, author_avatar)
}

fn resolve_message_kind(
    raw: &Value,
    raw_type: &str,
    content: &mut String,
    first_url: &str,
) -> (u8, &'static str) {
    if is_oopz_image_message(raw) {
        if first_url.starts_with("https://") {
            first_url.clone_into(content);
        }
        return (2, "IMAGE");
    }
    let (kind, summary) = match raw_type {
        "VIDEO" => (3, "VIDEO"),
        "FILE" => (4, "FILE"),
        "AUDIO" => (8, "AUDIO"),
        _ => (1, "TEXT"),
    };
    (kind, summary)
}

pub(crate) fn normalize_oopz_message(
    raw: &Value,
    is_dm: bool,
    self_uid: &str,
    cache: &OopzCache,
) -> Option<Value> {
    let msg_id = str_any(raw, &["messageId", "serverMessageId", "id"]);
    if msg_id.is_empty() {
        return None;
    }
    let area_id = str_any(raw, &["area"]);
    let channel_id = str_any(raw, &["channel"]);
    let person = str_any(raw, &["person", "uid", "sender"]);
    let target = str_any(raw, &["target"]);
    let resolved_target = if is_dm {
        resolve_dm_peer(&person, &target, self_uid)
    } else {
        target
    };
    let raw_ts = str_any(raw, &["timestamp"]);
    let create_at = if raw_ts.is_empty() {
        raw.get("timestamp")
            .and_then(Value::as_i64)
            .map_or(0, |v| if v > 10_000_000_000_000 { v / 1000 } else { v })
    } else {
        timestamp_to_ms(&raw_ts)
    };
    let resolved_area = if area_id.is_empty() && !is_dm {
        cache.area_of_channel(&channel_id).unwrap_or_default()
    } else {
        area_id
    };
    cache.remember_message(
        &msg_id,
        CachedMessage {
            area_id: resolved_area.clone(),
            channel_id: channel_id.clone(),
            raw_timestamp: raw_ts.clone(),
            person: person.clone(),
            is_dm,
            target_uid: resolved_target.clone(),
        },
    );
    if is_dm && !channel_id.is_empty() && !resolved_target.is_empty() {
        cache.remember_dm_target(&channel_id, &resolved_target);
    }

    let raw_type = str_any(raw, &["type"]);
    let mut content = raw
        .get("content")
        .and_then(Value::as_str)
        .or_else(|| raw.get("text").and_then(Value::as_str))
        .unwrap_or_default()
        .to_owned();
    let first_att = raw
        .get("attachments")
        .and_then(Value::as_array)
        .and_then(|a| a.first());
    let first_url = first_att.map(|a| str_any(a, &["url"])).unwrap_or_default();
    let (kind, summary_type) = resolve_message_kind(raw, &raw_type, &mut content, &first_url);
    let summary_type = if summary_type == "TEXT" {
        raw_type.as_str()
    } else {
        summary_type
    };

    let (author_name, author_avatar) = author_display(&person, cache);
    let is_bot = raw
        .get("senderIsBot")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let updated_at = raw.get("editTime").and_then(Value::as_i64).unwrap_or(0);
    let quote = raw
        .get("referenceMessage")
        .filter(|q| q.is_object())
        .and_then(|q| normalize_oopz_message(q, is_dm, self_uid, cache));

    Some(json!({
        "platform": "oopz",
        "id": msg_id,
        "rong_id": msg_id,
        "msg_id": msg_id,
        "channel_id": channel_id,
        "guild_id": resolved_area,
        "type": kind,
        "content": content,
        "create_at": create_at,
        "updated_at": updated_at,
        "raw_timestamp": raw_ts,
        "author": {
            "id": person,
            "username": author_name,
            "nickname": author_name,
            "avatar": author_avatar,
            "is_sys": is_bot
        },
        "quote": quote,
        "attachments": attachment_summary(first_att, summary_type),
        "oopzAttachments": raw.get("attachments").cloned().unwrap_or(Value::Null),
        "reactions": []
    }))
}

fn handle_chat_frame(
    body: &Value,
    is_dm: bool,
    self_uid: &str,
    cache: &OopzCache,
) -> Vec<GatewayEvent> {
    let data = unwrap_nested(body);
    let Some(norm) = normalize_oopz_message(&data, is_dm, self_uid, cache) else {
        return Vec::new();
    };
    let msg_id = str_any(&norm, &["id"]);
    let channel_id = str_any(&norm, &["channel_id"]);
    let from_uid = norm["author"]["id"].as_str().unwrap_or("").to_owned();
    let ts = norm["create_at"].as_i64().unwrap_or(0);
    let kind = norm["type"].as_u64().unwrap_or(1);
    let content = norm["content"].as_str().unwrap_or("").to_owned();
    if is_dm {
        let target = str_any(&data, &["target"]);
        let peer = resolve_dm_peer(&from_uid, &target, self_uid);
        if !channel_id.is_empty() && !peer.is_empty() {
            cache.remember_dm_target(&channel_id, &peer);
        }
        return vec![GatewayEvent::Event(json!({
            "platform": "oopz",
            "channelType": "PERSON",
            "type": "PRIVATE_MSG",
            "toUserId": peer,
            "target_id": peer,
            "fromUserId": from_uid,
            "msgId": msg_id,
            "msgTimestamp": ts,
            "content": { "type": kind, "content": content },
            "extra": {
                "type": kind,
                "code": channel_id,
                "raw_timestamp": norm["raw_timestamp"],
                "author": norm["author"],
                "quote": norm["quote"],
                "attachments": norm["attachments"]
            }
        }))];
    }
    let area_id = str_any(&norm, &["guild_id"]);
    vec![GatewayEvent::Event(json!({
        "platform": "oopz",
        "channelType": "GROUP",
        "type": "CHANNEL_MSG",
        "toUserId": channel_id,
        "target_id": channel_id,
        "fromUserId": from_uid,
        "msgId": msg_id,
        "msgTimestamp": ts,
        "content": { "type": kind, "content": content },
        "extra": {
            "type": kind,
            "guild_id": area_id,
            "raw_timestamp": norm["raw_timestamp"],
            "author": norm["author"],
            "quote": norm["quote"],
            "attachments": norm["attachments"]
        }
    }))]
}

fn handle_edit_frame(body: &Value, is_guild: bool) -> Vec<GatewayEvent> {
    let data = unwrap_nested(body);
    let msg_id = str_any(&data, &["messageId", "serverMessageId"]);
    let channel_id = str_any(&data, &["channel"]);
    if msg_id.is_empty() || channel_id.is_empty() {
        return Vec::new();
    }
    let text = data
        .get("text")
        .and_then(Value::as_str)
        .or_else(|| data.get("content").and_then(Value::as_str))
        .unwrap_or_default();
    let updated_at = data.get("editTime").and_then(Value::as_i64).unwrap_or(0);
    let sys_type = if is_guild {
        "message_updated"
    } else {
        "private_message_updated"
    };
    let mut payload = json!({
        "rong_id": msg_id,
        "msg_id": msg_id,
        "content": text,
        "updated_at": updated_at
    });
    if is_guild {
        payload["channel_id"] = Value::String(channel_id);
    } else {
        payload["code"] = Value::String(channel_id);
    }
    vec![GatewayEvent::Event(json!({
        "platform": "oopz",
        "type": "SYS_MSG",
        "content": { "type": sys_type, "body": payload }
    }))]
}

fn handle_recall_frame(body: &Value, is_guild: bool) -> Vec<GatewayEvent> {
    let data = unwrap_nested(body);
    let msg_id = str_any(&data, &["messageId", "serverMessageId"]);
    let channel_id = str_any(&data, &["channel"]);
    if msg_id.is_empty() || channel_id.is_empty() {
        return Vec::new();
    }
    let area_id = str_any(&data, &["area"]);
    let sys_type = if is_guild {
        "deleted_message"
    } else {
        "private_message_deleted"
    };
    let mut payload = json!({ "rong_id": msg_id, "msg_id": msg_id });
    if is_guild {
        payload["channel_id"] = Value::String(channel_id);
        payload["guild_id"] = Value::String(area_id);
    } else {
        payload["code"] = Value::String(channel_id);
    }
    vec![GatewayEvent::Event(json!({
        "platform": "oopz",
        "type": "SYS_MSG",
        "content": { "type": sys_type, "body": payload }
    }))]
}

fn handle_reaction_frame(body: &Value, is_guild: bool) -> Vec<GatewayEvent> {
    let data = unwrap_nested(body);
    let msg_id = str_any(&data, &["messageId", "serverMessageId"]);
    let channel_id = str_any(&data, &["channel"]);
    let emoji = str_any(&data, &["emoji"]);
    if msg_id.is_empty() || channel_id.is_empty() || emoji.is_empty() {
        return Vec::new();
    }
    let user_id = str_any(&data, &["person", "uid", "operator"]);
    let add = str_any(&data, &["type"]) != "WITHDRAWN";
    let sys_type = match (is_guild, add) {
        (true, true) => "added_reaction",
        (true, false) => "deleted_reaction",
        (false, true) => "private_add_reaction",
        (false, false) => "private_delete_reaction",
    };
    let mut payload = json!({
        "rong_id": msg_id,
        "msg_id": msg_id,
        "user_id": user_id,
        "emoji": { "id": emoji, "name": emoji }
    });
    if is_guild {
        payload["channel_id"] = Value::String(channel_id);
    } else {
        payload["code"] = Value::String(channel_id);
    }
    vec![GatewayEvent::Event(json!({
        "platform": "oopz",
        "type": "SYS_MSG",
        "content": { "type": sys_type, "body": payload }
    }))]
}

fn handle_voice_presence(body: &Value, joined: bool, cache: &OopzCache) -> Vec<GatewayEvent> {
    let data = unwrap_nested(body);
    let area = str_any(&data, &["area"]);
    let channel = str_any(&data, &["channel"]);
    let sys_type = if joined {
        "joined_channel"
    } else {
        "exited_channel"
    };
    let persons: Vec<String> = data
        .get("persons")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let mut out = Vec::new();
    for p_uid in persons {
        cache.set_voice_member(&area, &channel, &p_uid, joined);
        cache.emit_voice_bus(OopzVoiceBusEvent::PeerState {
            area: area.clone(),
            channel: channel.clone(),
            uid: p_uid.clone(),
            joined,
        });
        let info = cache.person(&p_uid);
        let name = info.as_ref().map(|x| x.name.clone()).unwrap_or_default();
        let avatar = info.map(|x| x.avatar).unwrap_or_default();
        out.push(GatewayEvent::Event(json!({
            "platform": "oopz",
            "type": "SYS_MSG",
            "content": {
                "type": sys_type,
                "body": {
                    "id": p_uid,
                    "username": name,
                    "nickname": name,
                    "avatar": avatar,
                    "channel": { "id": channel, "guild_id": area }
                }
            }
        })));
    }
    out
}

fn handle_live_frame(body: &Value, cache: &OopzCache) -> Vec<GatewayEvent> {
    let data = unwrap_nested(body);
    let area = str_any(&data, &["area"]);
    let channel = str_any(&data, &["channel"]);
    let uid = str_any(&data, &["uid"]);
    let in_live = str_any(&data, &["state"]) == "OPEN";
    let res = parse_resolution_value(&str_any(&data, &["dimensions"]));
    let fps = parse_fps_value(&str_any(&data, &["framerate"]));
    let limit = data.get("peopleLimit").and_then(Value::as_u64).unwrap_or(0);
    cache.emit_voice_bus(OopzVoiceBusEvent::PeerState {
        area: area.clone(),
        channel: channel.clone(),
        uid: uid.clone(),
        joined: true,
    });
    vec![GatewayEvent::Event(json!({
        "platform": "oopz",
        "type": "SYS_MSG",
        "content": {
            "type": "live_status_changed",
            "body": {
                "user": {
                    "id": uid,
                    "live_info": {
                        "in_live": in_live,
                        "resolution": res,
                        "frame_rate": fps,
                        "live_start_time": 0,
                        "audience_count": 0,
                        "audience_limit": limit
                    }
                },
                "channel": { "id": channel, "guild_id": area }
            }
        }
    }))]
}

fn handle_control_frame(
    event: i64,
    body: &Value,
    self_uid: &str,
    cache: &OopzCache,
) -> Vec<GatewayEvent> {
    let data = unwrap_nested(body);
    let area = str_any(&data, &["area"]);
    match event {
        11 => {
            let disable_to = data.get("disableTo").and_then(Value::as_i64).unwrap_or(0);
            cache.emit_voice_bus(OopzVoiceBusEvent::VoiceDisabled {
                area: area.clone(),
                disable_to,
            });
            vec![GatewayEvent::Event(json!({
                "platform": "oopz",
                "type": "SYS_MSG",
                "target_id": area,
                "content": {
                    "type": "user_state_change",
                    "body": { "user_id": self_uid, "disableTo": disable_to }
                }
            }))]
        }
        13 => {
            let from = str_any(&data, &["from", "fromChannel"]);
            let to = str_any(&data, &["to", "toChannel"]);
            cache.emit_voice_bus(OopzVoiceBusEvent::Moved {
                area: area.clone(),
                to: to.clone(),
            });
            vec![GatewayEvent::Event(json!({
                "platform": "oopz",
                "type": "SYS_MSG",
                "content": {
                    "type": "move_to_channel",
                    "body": { "id": to, "area": area, "from": from }
                }
            }))]
        }
        17 => {
            let channel = str_any(&data, &["channel"]);
            cache.emit_voice_bus(OopzVoiceBusEvent::Kicked {
                area: area.clone(),
                channel: channel.clone(),
            });
            vec![GatewayEvent::Event(json!({
                "platform": "oopz",
                "type": "SYS_MSG",
                "content": {
                    "type": "exited_channel",
                    "body": {
                        "id": self_uid,
                        "kicked": true,
                        "channel": { "id": channel, "guild_id": area }
                    }
                }
            }))]
        }
        _ => Vec::new(),
    }
}

pub(crate) fn handle_frame(frame: &Frame, self_uid: &str, cache: &OopzCache) -> Vec<GatewayEvent> {
    match frame.event {
        9 => handle_chat_frame(&frame.body, false, self_uid, cache),
        7 => handle_chat_frame(&frame.body, true, self_uid, cache),
        57 | 56 => handle_edit_frame(&frame.body, frame.event == 57),
        8 | 6 => handle_recall_frame(&frame.body, frame.event == 8),
        32 | 31 => handle_reaction_frame(&frame.body, frame.event == 32),
        19 | 20 => handle_voice_presence(&frame.body, frame.event == 20, cache),
        33 => handle_live_frame(&frame.body, cache),
        11 | 13 | 17 => handle_control_frame(frame.event, &frame.body, self_uid, cache),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_gateway_envelope() {
        let raw = encode_frame(253, &json!({ "person": "u1", "reconnect": 0 })).unwrap();
        let f = decode_frame(&raw).unwrap();
        assert_eq!(f.event, 253);
        assert_eq!(f.body["person"], "u1");
    }

    #[test]
    fn normalizes_ws_channel_message_edit_and_recall() {
        let cache = OopzCache::default();
        let f9 = decode_frame(
            r#"{"time":"1794813653678","event":9,"body":"{\"type\":\"TEXT\",\"data\":\"{\\\"area\\\":\\\"a1\\\",\\\"channel\\\":\\\"c1\\\",\\\"messageId\\\":\\\"m1\\\",\\\"timestamp\\\":\\\"1794813653660402\\\",\\\"person\\\":\\\"u1\\\",\\\"content\\\":\\\"hello\\\"}\"}"}"#,
        )
        .unwrap();
        let evs = handle_frame(&f9, "u2", &cache);
        assert_eq!(evs.len(), 1);
        let GatewayEvent::Event(v) = &evs[0] else {
            panic!();
        };
        assert_eq!(v["channelType"], "GROUP");
        assert_eq!(v["msgId"], "m1");
        assert_eq!(v["msgTimestamp"], 1_794_813_653_660i64);
        assert_eq!(
            cache.message_meta("m1").unwrap().raw_timestamp,
            "1794813653660402"
        );

        let f33 = decode_frame(
            r#"{"time":"1","event":33,"body":"{\"area\":\"a1\",\"channel\":\"c1\",\"uid\":\"u1\",\"state\":\"OPEN\",\"framerate\":\"60帧\",\"dimensions\":\"1080p\",\"peopleLimit\":20}"}"#,
        )
        .unwrap();
        let ev33 = handle_frame(&f33, "u2", &cache);
        let GatewayEvent::Event(v33) = &ev33[0] else {
            panic!();
        };
        assert_eq!(v33["content"]["type"], "live_status_changed");
        assert_eq!(
            v33["content"]["body"]["user"]["live_info"]["resolution"],
            1080
        );
        assert_eq!(
            v33["content"]["body"]["user"]["live_info"]["frame_rate"],
            60
        );
    }

    #[test]
    fn normalizes_text_type_image_message_and_preserves_plain_text() {
        let cache = OopzCache::default();
        let url = "https://cdn.oopz.cn/img/pic.png";
        let raw_img = json!({
            "messageId": "m-img",
            "area": "a1",
            "channel": "c1",
            "person": "u1",
            "timestamp": "1794813653660402",
            "type": "TEXT",
            "content": "![IMAGEw16h16](file-key-1)",
            "attachments": [{
                "fileKey": "file-key-1",
                "url": url,
                "width": 16,
                "height": 16,
                "fileSize": 454,
                "displayName": "pic.png",
                "attachmentType": "IMAGE"
            }]
        });
        let norm_img = normalize_oopz_message(&raw_img, false, "me", &cache).unwrap();
        assert_eq!(norm_img["type"], 2);
        assert_eq!(norm_img["content"], url);
        assert_eq!(norm_img["attachments"]["type"], "image");
        assert_eq!(norm_img["attachments"]["url"], url);

        let raw_plain = json!({
            "messageId": "m-txt",
            "area": "a1",
            "channel": "c1",
            "person": "u1",
            "timestamp": "1794813653660403",
            "type": "TEXT",
            "content": "TEXT about ![IMAGEw16h16](k) inside prose",
            "attachments": []
        });
        let norm_plain = normalize_oopz_message(&raw_plain, false, "me", &cache).unwrap();
        assert_eq!(norm_plain["type"], 1);
        assert_eq!(
            norm_plain["content"],
            "TEXT about ![IMAGEw16h16](k) inside prose"
        );
        assert!(norm_plain["attachments"].is_null());
    }

    #[test]
    fn inbound_dm_records_peer_as_dm_target_and_cached_target_uid() {
        let cache = OopzCache::default();
        let raw_inbound = json!({
            "messageId": "dm-1",
            "channel": "dm-chan-1",
            "person": "other",
            "target": "me",
            "timestamp": "1794813653660402",
            "type": "TEXT",
            "content": "hi"
        });
        normalize_oopz_message(&raw_inbound, true, "me", &cache).unwrap();
        assert_eq!(cache.dm_target("dm-chan-1").as_deref(), Some("other"));
        assert_eq!(cache.message_meta("dm-1").unwrap().target_uid, "other");

        let raw_outbound = json!({
            "messageId": "dm-2",
            "channel": "dm-chan-2",
            "person": "me",
            "target": "peer-2",
            "timestamp": "1794813653660403",
            "type": "TEXT",
            "content": "yo"
        });
        normalize_oopz_message(&raw_outbound, true, "me", &cache).unwrap();
        assert_eq!(cache.dm_target("dm-chan-2").as_deref(), Some("peer-2"));
        assert_eq!(cache.message_meta("dm-2").unwrap().target_uid, "peer-2");
    }

    #[test]
    fn reaction_frame_does_not_misattribute_anchor_as_reactor() {
        let cache = OopzCache::default();
        let f31_anchor_only = Frame {
            event: 31,
            body: json!({
                "messageId": "dm-1",
                "channel": "dm-chan-1",
                "emoji": "👍",
                "type": "REPLY",
                "anchor": "author-1"
            }),
        };
        let evs = handle_frame(&f31_anchor_only, "me", &cache);
        let GatewayEvent::Event(v) = &evs[0] else {
            panic!();
        };
        assert_eq!(v["content"]["body"]["user_id"], "");

        let f31_with_person = Frame {
            event: 31,
            body: json!({
                "messageId": "dm-1",
                "channel": "dm-chan-1",
                "emoji": "👍",
                "type": "REPLY",
                "person": "reactor-1",
                "anchor": "author-1"
            }),
        };
        let evs2 = handle_frame(&f31_with_person, "me", &cache);
        let GatewayEvent::Event(v2) = &evs2[0] else {
            panic!();
        };
        assert_eq!(v2["content"]["body"]["user_id"], "reactor-1");
    }
}
