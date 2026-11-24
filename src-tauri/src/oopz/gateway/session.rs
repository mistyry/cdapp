use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc, watch};
use tokio::time::{Instant, sleep_until, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;

use super::super::api::OopzApi;
use super::super::cache::{GatewaySubCmd, OopzCache};
use super::dispatch::handle_frame;
use super::protocol::{build_ws_url, decode_ws_message, encode_frame, login_body};
use crate::platform::types::{GatewayEvent, ReadyKind};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
const HEARTBEAT_EVERY: Duration = Duration::from_secs(10);
const HEARTBEAT_TIMEOUT: Duration = Duration::from_secs(10);
const MIN_BACKOFF: Duration = Duration::from_secs(1);
const MAX_BACKOFF: Duration = Duration::from_secs(60);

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

async fn run<F>(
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
