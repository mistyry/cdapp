use std::sync::mpsc::TrySendError;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};

use super::super::bridge::{Frame, Vendor, Watch, WatchEvent, WatchParams, WatchSink};
use super::super::signaling::ShareSignaling;
use super::frames::{Frames, Gate, forwarder, pack};
use super::pacing::{
    REFRESH_EVERY, Why, call, check_key_later, key_overdue, own_vendor, rearm, renew, request_key,
    until,
};
use super::{Control, Request, StateSink, Volume, WatchState};
use crate::error::{AppError, AppResult};

const JOIN_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RESUMES: u32 = 3;

#[allow(clippy::too_many_arguments)]
pub(super) async fn run(
    signaling: &dyn ShareSignaling,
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
            ),
        )
        .await;
        super::super::start::retire(held);
        let Err(e) = r else { return Ok(()) };
        if matches!(e, AppError::Cancelled) {
            return Ok(());
        }
        let go = resumes
            .recover(e, &mut rebuilt, &mut voice, &mut stop, |e, n| {
                log::warn!("语音重建期间观看中断：{e}；等待语音恢复后重新观看 {n}/{MAX_RESUMES}");
                state(WatchState::Waiting);
            })
            .await?;
        if !go {
            return Ok(());
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
async fn watch_once(
    signaling: &dyn ShareSignaling,
    req: &Request,
    control: &mut mpsc::UnboundedReceiver<Control>,
    state: &StateSink,
    frames: Frames,
    volume: &Volume,
    voice: &mut super::super::push::Voice,
    held: &mut Option<Watch>,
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
                _ = refresh.tick() => renew(signaling, req, held).await?,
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
                        retry = request_key(held, &mut last_key, Why::Decoder).await.or(retry);
                    }
                    Some(Control::Redirected { complete }) => {
                        if paused {
                            state(WatchState::Paused { paused });
                        }
                        let why = if replay && !complete { Why::Incomplete } else { Why::Redirected };
                        request_key(held, &mut last_key, why).await;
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
                    retry = request_key(held, &mut last_key, Why::Dropped).await.or(retry);
                }
                () = until(retry) => {
                    retry = None;
                    if key_overdue(&gate, paused, waiting) {
                        retry = request_key(held, &mut last_key, Why::Dropped).await;
                    }
                }
                e = events.recv() => match e {
                    Some(WatchEvent::RoomState(0)) => {
                        if !joined {
                            joined = true;
                            log::info!("已进入分享房间，等待画面");
                            wait(&mut waiting);
                        }
                    }
                    Some(WatchEvent::RoomState(code)) if code < 0 => {
                        if code == -1000 || code == -1010 {
                            log::warn!("分享房间报告令牌无效：{code}");
                            renew(signaling, req, held).await?;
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
                        request_key(held, &mut last_key, Why::Subscribed).await;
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
                            request_key(held, &mut last_key, Why::Resumed).await;
                            retry = check_key_later(retry, tokio::time::Instant::now());
                        }
                    }
                    Some(WatchEvent::TokenWillExpire) => renew(signaling, req, held).await?,
                    Some(WatchEvent::Stats { kbps, width, height, stalls }) => {
                        state(WatchState::Stats { kbps, width, height, stalls });
                    }
                    Some(WatchEvent::Volume { raw: 0, volume, why }) => {
                        log::info!("已应用屏幕共享音量 {volume}：{why}");
                    }
                    Some(WatchEvent::Volume { raw, volume, why }) => {
                        log::warn!("应用屏幕共享音量 {volume} 失败：{raw}，{why}");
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
