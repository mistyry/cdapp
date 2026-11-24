use std::time::Duration;

use super::super::bridge::{BridgeError, Vendor, Watch};
use super::super::signaling::ShareSignaling;
use super::Request;
use super::frames::Gate;
use crate::error::{AppError, AppResult};

pub(super) const KEY_FRAME_EVERY: Duration = Duration::from_secs(1);
pub(super) const OWN_KEY_FRAME_EVERY: Duration = Duration::from_secs(5);
pub(super) const AGORA_REJOIN_EVERY: Duration = Duration::from_secs(10);
pub(super) const KEY_CHECK_AFTER: Duration = Duration::from_secs(2);
pub(super) const REFRESH_EVERY: Duration = Duration::from_secs(12 * 3600);

pub(super) async fn call<T: Send + 'static>(
    held: &mut Option<Watch>,
    f: impl FnOnce(&Watch) -> Result<T, BridgeError> + Send + 'static,
) -> AppResult<T> {
    let w = held
        .take()
        .ok_or_else(|| AppError::Other("观看已结束".into()))?;
    let (r, w) = super::super::start::native(move || Ok((f(&w), w))).await?;
    *held = Some(w);
    r.map_err(|e| AppError::Other(e.to_string()))
}

pub(super) fn own_vendor(live: Option<Vendor>) -> AppResult<Vendor> {
    live.ok_or_else(|| AppError::Other("没有在屏幕共享".into()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Why {
    Subscribed,
    Decoder,
    Dropped,
    Redirected,
    Incomplete,
    Resumed,
}

pub(super) fn rearm(gate: &Gate, paused: bool, waiting: bool) {
    if waiting && !paused {
        gate.want_frame(true);
    }
}

pub(super) async fn until(at: Option<tokio::time::Instant>) {
    match at {
        Some(t) => tokio::time::sleep_until(t).await,
        None => std::future::pending().await,
    }
}

pub(super) fn key_overdue(gate: &Gate, paused: bool, waiting: bool) -> bool {
    !paused && !waiting && gate.waiting()
}

pub(super) fn check_key_later(
    retry: Option<tokio::time::Instant>,
    now: tokio::time::Instant,
) -> Option<tokio::time::Instant> {
    retry.or(Some(now + KEY_CHECK_AFTER))
}

pub(super) fn throttled(
    last: Option<tokio::time::Instant>,
    now: tokio::time::Instant,
    every: Duration,
) -> Option<tokio::time::Instant> {
    last.map(|t| t + every).filter(|due| *due > now)
}

pub(super) async fn request_key(
    held: &mut Option<Watch>,
    last: &mut Option<tokio::time::Instant>,
    why: Why,
) -> Option<tokio::time::Instant> {
    let target = held.as_ref().map(|w| (w.is_own(), w.vendor()))?;
    let now = tokio::time::Instant::now();
    let every = key_interval(target, why)?;
    if let Some(due) = throttled(*last, now, every) {
        return Some(due);
    }
    *last = Some(now);
    match target {
        (false, Vendor::Agora) => log::info!("Agora 画面需要关键帧（{why:?}），重新进入分享房间"),
        (true, Vendor::Volc) => log::info!("自看画面需要关键帧（{why:?}），推流端重建编码"),
        _ => {}
    }
    if let Err(e) = call(held, Watch::key_frame).await {
        log::debug!("请求关键帧失败：{e}");
    }
    None
}

pub(super) fn key_interval((own, vendor): (bool, Vendor), why: Why) -> Option<Duration> {
    Some(match (own, vendor, why) {
        (true, Vendor::Volc, Why::Decoder | Why::Dropped | Why::Incomplete) => OWN_KEY_FRAME_EVERY,
        (true, Vendor::Volc, _) | (false, Vendor::Agora, Why::Subscribed | Why::Resumed) => {
            return None;
        }
        (_, _, Why::Subscribed | Why::Redirected | Why::Incomplete | Why::Resumed) => {
            Duration::ZERO
        }
        (false, Vendor::Agora, _) => AGORA_REJOIN_EVERY,
        _ => KEY_FRAME_EVERY,
    })
}

pub(super) async fn fetch_watch_token(
    signaling: &dyn ShareSignaling,
    req: &Request,
) -> AppResult<String> {
    Ok(signaling
        .refresh_watch(&req.channel_id, &req.liver)
        .await?
        .token)
}

pub(super) async fn renew(
    signaling: &dyn ShareSignaling,
    req: &Request,
    held: &mut Option<Watch>,
) -> AppResult<()> {
    if req.own() {
        return Ok(());
    }
    let token = fetch_watch_token(signaling, req).await?;
    call(held, move |w| w.token(&token)).await?;
    log::info!("观看令牌已续期");
    Ok(())
}
