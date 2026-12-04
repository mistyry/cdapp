use std::sync::Arc;
use std::sync::mpsc::TrySendError;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};

use super::super::bridge::{Frame, Vendor, Watch, WatchEvent, WatchParams, WatchSink};
use super::super::signaling::ShareSignaling;
use super::super::viewers::{OOPZ_JOIN_RETRY_INTERVAL, ViewerResolver};
use super::frames::{Frames, Gate, forwarder, pack};
use super::pacing::{
    REFRESH_EVERY, Why, call, check_key_later, key_overdue, own_vendor, rearm, renew, request_key,
    until,
};
use super::viewers::{
    WatchViewers, on_peers_reset, on_rejoin_outcome, on_watch_data_stream, on_watch_peer,
    on_watch_room_ready, retire_watch,
};
use super::{Control, Request, StateSink, Volume, WatchState};
use crate::error::{AppError, AppResult};

const JOIN_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RESUMES: u32 = 3;

#[allow(clippy::too_many_arguments)]
pub(super) async fn run(
    signaling: &Arc<dyn ShareSignaling>,
    req: &Request,
    mut stop: oneshot::Receiver<()>,
    mut control: mpsc::UnboundedReceiver<Control>,
    state: &StateSink,
    frames: Frames,
    volume: &Volume,
    voice: super::super::push::VoiceEnded,
    mut rebuilt: super::super::push::Rebuilt,
) -> AppResult<()> {
    use futures_util::FutureExt;
    let mut voice = voice.fuse();
    let mut resumes = super::super::push::Resumes::new(&mut rebuilt);
    loop {
        resumes.sync(&mut rebuilt);
        let mut held = None;
        let mut leave_payload = None;
        let r = super::super::start::until_stopped(
            &mut stop,
            watch_once(
                signaling,
                req,
                &mut control,
                state,
                frames.clone(),
                volume,
                &mut voice,
                &mut held,
                &mut leave_payload,
            ),
        )
        .await;
        retire_watch(&mut held, &mut leave_payload).await;
        let Err(e) = r else { return Ok(()) };
        if matches!(e, AppError::Cancelled) {
            return Ok(());
        }
        let go = resumes
            .recover(e, &mut rebuilt, &mut voice, &mut stop, |e, n| {
                log::warn!("语音重建期间观看中断：{e}；等待语音恢复后重新观看 {n}/{MAX_RESUMES}");
                state(WatchState::Waiting);
                if !req.own() {
                    state(WatchState::Viewers {
                        viewers: Vec::new(),
                        limit: None,
                    });
                }
            })
            .await?;
        if !go {
            return Ok(());
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
async fn watch_once(
    signaling: &Arc<dyn ShareSignaling>,
    req: &Request,
    control: &mut mpsc::UnboundedReceiver<Control>,
    state: &StateSink,
    frames: Frames,
    volume: &Volume,
    voice: &mut super::super::push::Voice,
    held: &mut Option<Watch>,
    leave_payload: &mut Option<Vec<u8>>,
) -> AppResult<()> {
    let own = req.own();
    let cred = if own {
        None
    } else {
        let c = super::super::push::until_voice_ends(
            voice,
            signaling.start_watch(&req.channel_id, &req.liver),
        )
        .await?;
        if c.vendor == Vendor::Agora {
            super::super::push::until_voice_ends(voice, async {
                super::super::agora_sdk::sync().await;
                Ok(())
            })
            .await?;
            if !super::super::agora_sdk::ready() {
                return Err(AppError::Other("Agora 观看组件不可用".into()));
            }
        }
        Some(c)
    };
    let vendor = match &cred {
        Some(c) => c.vendor,
        None => own_vendor(super::super::push::live_vendor())?,
    };
    let mut resolver = ViewerResolver::default();
    let mut viewers = WatchViewers::new(signaling.as_ref(), req, cred.as_ref());
    if own {
        log::info!("观看自己的屏幕共享：{vendor:?}");
    } else {
        log::info!("观看厂商：{vendor:?}");
    }
    let (need_key_tx, mut need_key) = mpsc::unbounded_channel::<()>();
    let replay = own && vendor == Vendor::Volc;
    frames.cache(replay);
    let gate = std::sync::Arc::new(Gate::new());
    let (queue, forward) = forwarder(frames, need_key_tx.clone());
    let g = gate.clone();
    let (seen_tx, mut seen) = mpsc::unbounded_channel::<()>();
    let on_frame = move |f: &Frame<'_>| {
        let (pass, first) = g.pass(f.key);
        if !pass {
            return;
        }
        if first {
            let _ = seen_tx.send(());
        }
        if let Err(TrySendError::Full(_)) = queue.try_send(pack(f)) {
            g.need_key();
            let _ = need_key_tx.send(());
        }
    };
    let (tx, mut events) = mpsc::unbounded_channel();
    let r = req.clone();
    let level = volume.load(std::sync::atomic::Ordering::Relaxed);
    let start = super::super::start::native(move || {
        let sink = WatchSink {
            events: tx,
            frame: Box::new(on_frame),
        };
        let Some(c) = cred else {
            return Watch::own(vendor, sink).map_err(|e| AppError::Other(e.to_string()));
        };
        let v = c.credentials;
        let rtc_uid = c.rtc_user_id.as_deref().unwrap_or(&r.user_id);
        let rtc_liver = c.rtc_liver.as_deref().unwrap_or(&r.liver);
        Watch::start(
            vendor,
            &WatchParams {
                app_id: &v.app_id,
                room: &v.channel_name,
                uid: rtc_uid,
                token: &v.token,
                liver: rtc_liver,
                volume: level,
            },
            sink,
        )
        .map_err(|e| AppError::Other(e.to_string()))
    });
    let watch = super::super::push::until_voice_ends(voice, start).await?;
    *held = Some(watch);

    let result = async {
        let deadline = tokio::time::sleep(JOIN_TIMEOUT);
        tokio::pin!(deadline);
        let mut joined = false;
        let mut refresh = tokio::time::interval(REFRESH_EVERY);
        refresh.tick().await;
        let mut last_key: Option<tokio::time::Instant> = None;
        let mut retry: Option<tokio::time::Instant> = None;
        let mut oopz_retry: Option<tokio::time::Instant> = None;
        let mut paused = false;
        let mut waiting = false;
        let wait = |waiting: &mut bool| {
            *waiting = true;
            gate.want_frame(true);
            state(WatchState::Waiting);
        };
        loop {
            tokio::select! {
                () = &mut *voice => return Err(AppError::Other("已退出语音频道".into())),
                () = &mut deadline, if !joined => return Err(AppError::Other("进入分享房间超时".into())),
                _ = refresh.tick() => renew(signaling.as_ref(), req, held).await?,
                (list, limit) = resolver.next() => {
                    state(WatchState::Viewers { viewers: list, limit });
                }
                Some(()) = seen.recv() => {
                    if waiting && !paused {
                        waiting = false;
                        log::info!("等待中收到画面，恢复播放");
                        state(WatchState::Playing);
                    }
                }
                c = control.recv() => match c {
                    Some(Control::KeyFrame) => {
                        gate.need_key();
                        let res = request_key(held, &mut last_key, Why::Decoder).await;
                        on_rejoin_outcome(
                            res.rejoin,
                            &mut viewers,
                            &mut resolver,
                            joined,
                            leave_payload,
                            &mut oopz_retry,
                            signaling,
                            state,
                        );
                        retry = res.retry_at.or(retry);
                    }
                    Some(Control::Redirected { complete }) => {
                        if paused {
                            state(WatchState::Paused { paused });
                        }
                        let why = if replay && !complete { Why::Incomplete } else { Why::Redirected };
                        let res = request_key(held, &mut last_key, why).await;
                        on_rejoin_outcome(
                            res.rejoin,
                            &mut viewers,
                            &mut resolver,
                            joined,
                            leave_payload,
                            &mut oopz_retry,
                            signaling,
                            state,
                        );
                    }
                    Some(Control::Volume) => {
                        let level = volume.load(std::sync::atomic::Ordering::Relaxed);
                        if let Err(e) = call(held, move |w| w.volume(level)).await {
                            log::warn!("调整屏幕共享音量失败：{e}");
                        }
                    }
                    None => std::future::pending::<()>().await,
                },
                Some(()) = need_key.recv() => {
                    if forward.is_finished() {
                        return Err(AppError::Other("画面已无法送达界面".into()));
                    }
                    let res = request_key(held, &mut last_key, Why::Dropped).await;
                    on_rejoin_outcome(
                        res.rejoin,
                        &mut viewers,
                        &mut resolver,
                        joined,
                        leave_payload,
                        &mut oopz_retry,
                        signaling,
                        state,
                    );
                    retry = res.retry_at.or(retry);
                }
                () = until(retry) => {
                    retry = None;
                    if key_overdue(&gate, paused, waiting) {
                        let res = request_key(held, &mut last_key, Why::Dropped).await;
                        on_rejoin_outcome(
                            res.rejoin,
                            &mut viewers,
                            &mut resolver,
                            joined,
                            leave_payload,
                            &mut oopz_retry,
                            signaling,
                            state,
                        );
                        retry = res.retry_at;
                    }
                }
                () = until(oopz_retry) => {
                    oopz_retry = None;
                    if !viewers.is_blocked()
                        && let WatchViewers::Oopz { state: ref mut oopz, .. } = viewers
                        && let Some(payload) = oopz.next_retry()
                    {
                        if let Err(e) = call(held, move |w| w.send_data(&payload)).await {
                            log::debug!("重试发送 OOPZ 加入观看消息失败：{e}");
                        }
                        oopz_retry = oopz
                            .needs_retry()
                            .then(|| tokio::time::Instant::now() + OOPZ_JOIN_RETRY_INTERVAL);
                    }
                }
                e = events.recv() => match e {
                    Some(WatchEvent::RoomState(0)) => {
                        if viewers.has_pending_reset() {
                            continue;
                        }
                        if !joined {
                            joined = true;
                            log::info!("已进入分享房间，等待画面");
                            wait(&mut waiting);
                        }
                        on_watch_room_ready(
                            &mut viewers,
                            &mut resolver,
                            held,
                            leave_payload,
                            &mut oopz_retry,
                            signaling,
                            state,
                        )
                        .await;
                    }
                    Some(WatchEvent::PeersReset) => {
                        on_peers_reset(
                            &mut viewers,
                            &mut resolver,
                            joined,
                            leave_payload,
                            &mut oopz_retry,
                            signaling,
                            state,
                        );
                    }
                    Some(WatchEvent::RoomState(code)) if code < 0 => {
                        if code == -1000 || code == -1010 {
                            log::warn!("分享房间报告令牌无效：{code}");
                            renew(signaling.as_ref(), req, held).await?;
                        } else {
                            return Err(AppError::Other(format!("分享连接已断开：{code}")));
                        }
                    }
                    Some(WatchEvent::RoomState(_)) => {}
                    Some(WatchEvent::Published) => {
                        gate.need_key();
                        call(held, Watch::subscribe).await?;
                        log::info!("分享者发布屏幕流，已订阅");
                        waiting = false;
                        gate.want_frame(false);
                        state(WatchState::Playing);
                        let res = request_key(held, &mut last_key, Why::Subscribed).await;
                        on_rejoin_outcome(
                            res.rejoin,
                            &mut viewers,
                            &mut resolver,
                            joined,
                            leave_payload,
                            &mut oopz_retry,
                            signaling,
                            state,
                        );
                        retry = check_key_later(retry, tokio::time::Instant::now());
                    }
                    Some(WatchEvent::Unpublished(reason)) => {
                        log::info!("分享者取消发布屏幕流：{reason}");
                        gate.need_key();
                        if joined && !paused {
                            wait(&mut waiting);
                        }
                    }
                    Some(WatchEvent::Paused(p)) => {
                        if p != paused {
                            paused = p;
                            log::info!("分享者{}屏幕共享", if p { "暂停了" } else { "恢复了" });
                            state(WatchState::Paused { paused: p });
                        }
                        rearm(&gate, paused, waiting);
                        if !p {
                            let res = request_key(held, &mut last_key, Why::Resumed).await;
                            on_rejoin_outcome(
                                res.rejoin,
                                &mut viewers,
                                &mut resolver,
                                joined,
                                leave_payload,
                                &mut oopz_retry,
                                signaling,
                                state,
                            );
                            retry = check_key_later(retry, tokio::time::Instant::now());
                        }
                    }
                    Some(WatchEvent::TokenWillExpire) => renew(signaling.as_ref(), req, held).await?,
                    Some(WatchEvent::Stats { kbps, width, height, stalls }) => {
                        state(WatchState::Stats { kbps, width, height, stalls });
                    }
                    Some(WatchEvent::Volume { raw: 0, volume, why }) => {
                        log::info!("已应用屏幕共享音量 {volume}：{why}");
                    }
                    Some(WatchEvent::Volume { raw, volume, why }) => {
                        log::warn!("应用屏幕共享音量 {volume} 失败：{raw}，{why}");
                    }
                    Some(WatchEvent::PeerJoined(uid)) => {
                        on_watch_peer(&mut viewers, &mut resolver, joined, true, &uid, signaling, state);
                    }
                    Some(WatchEvent::PeerLeft(uid)) => {
                        on_watch_peer(&mut viewers, &mut resolver, joined, false, &uid, signaling, state);
                    }
                    Some(WatchEvent::DataStream { uid, data }) => {
                        if let Some(rejoin_payload) = on_watch_data_stream(
                            &mut viewers,
                            &mut resolver,
                            &mut oopz_retry,
                            uid,
                            &data,
                            std::time::Instant::now(),
                            signaling,
                            state,
                        ) && let Err(e) = call(held, move |w| w.send_data(&rejoin_payload)).await
                        {
                            log::debug!("补发 OOPZ 加入观看消息失败：{e}");
                        }
                    }
                    Some(WatchEvent::Ended) => {
                        log::info!("屏幕共享已停止，结束观看自己");
                        return Ok(());
                    }
                    None => return Err(AppError::Other("观看已结束".into())),
                },
            }
        }
    }
    .await;
    drop(forward);
    result
}
