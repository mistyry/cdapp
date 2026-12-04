use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};

use super::super::bridge::Event;
use super::super::fit;
use super::super::signaling::{ShareSignaling, ViewerProtocol};
use super::super::viewers::{
    HostAction, OOPZ_BROADCAST_INTERVAL, OopzHostViewers, PeerTracker, ViewerResolver,
};
use super::driver::{
    Push, RoomAction, VIDEO_FAILED, begin, renew, room_action, stop_remote, update,
};
use super::recovery::{MAX_RESUMES, Resumes, until_voice_ends};
use super::{Control, Rebuilt, Request, ShareEvent, Sink, VoiceEnded};
use crate::error::{AppError, AppResult};

const REFRESH_EVERY: Duration = Duration::from_secs(12 * 3600);

enum PushViewers {
    Rtc(PeerTracker),
    Oopz(OopzHostViewers),
}

fn emit_viewers(
    resolver: &mut ViewerResolver,
    signaling: &Arc<dyn ShareSignaling>,
    sink: &Sink,
    ids: &[String],
    limit: Option<u32>,
) {
    let viewers = resolver.emit(signaling, ids, limit);
    sink(ShareEvent::Viewers { viewers, limit });
}

fn emit_oopz_viewers(
    resolver: &mut ViewerResolver,
    signaling: &Arc<dyn ShareSignaling>,
    sink: &Sink,
    host: &OopzHostViewers,
) {
    emit_viewers(
        resolver,
        signaling,
        sink,
        &host.pid_strings(),
        host.effective_limit(),
    );
}

async fn broadcast_oopz(
    signaling: &dyn ShareSignaling,
    req: &Request,
    push: &mut Push,
    host: &mut OopzHostViewers,
) -> bool {
    let limit = signaling.audience_limit(&req.channel_id, &req.user_id);
    let payload = host.encode_broadcast(limit);
    if let Err(e) = push.call(move |l| l.send_data(&payload)).await {
        log::debug!("广播 OOPZ 观众列表失败：{e}");
    }
    host.sync_limit(limit)
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run(
    signaling: &Arc<dyn ShareSignaling>,
    req: &mut Request,
    mut stop: oneshot::Receiver<()>,
    mut control: mpsc::UnboundedReceiver<Control>,
    sink: &Sink,
    voice: VoiceEnded,
    mut rebuilt: Rebuilt,
    push: &mut Push,
) -> AppResult<()> {
    use futures_util::FutureExt;
    let mut voice = voice.fuse();
    let mut resumes = Resumes::new(&mut rebuilt);
    loop {
        resumes.sync(&mut rebuilt);
        let r = super::super::start::until_stopped(
            &mut stop,
            until_voice_ends(&mut voice, live(signaling, req, &mut control, sink, push)),
        )
        .await;
        let Err(e) = r else { return Ok(()) };
        if matches!(e, AppError::Cancelled) {
            return Ok(());
        }
        tokio::select! {
            biased;
            _ = &mut stop => return Ok(()),
            () = stop_remote(signaling.as_ref(), req, push) => {}
        }
        let go = resumes
            .recover(e, &mut rebuilt, &mut voice, &mut stop, |e, n| {
                log::warn!(
                    "语音重建期间屏幕共享中断：{e}；等待语音恢复后重新开播 {n}/{MAX_RESUMES}"
                );
                sink(ShareEvent::Viewers {
                    viewers: Vec::new(),
                    limit: None,
                });
            })
            .await?;
        if !go {
            return Ok(());
        }
    }
}

#[allow(clippy::too_many_lines)]
async fn live(
    signaling: &Arc<dyn ShareSignaling>,
    req: &mut Request,
    control: &mut mpsc::UnboundedReceiver<Control>,
    sink: &Sink,
    push: &mut Push,
) -> AppResult<()> {
    let (mut events, early) = begin(signaling.as_ref(), req, push).await?;
    let (width, height) = push.size;
    log::info!(
        "屏幕共享已发布：{width}x{height} {} 帧 {} kbps",
        req.tier.frame_rate,
        push.kbps
    );
    sink(ShareEvent::Live {
        width,
        height,
        watchable: true,
    });

    let mut resolver = ViewerResolver::default();
    let mut viewers = match signaling.viewer_protocol() {
        ViewerProtocol::RtcPeers => PushViewers::Rtc(PeerTracker::new(vec![push.rtc_uid.clone()])),
        ViewerProtocol::OopzDataStream => {
            PushViewers::Oopz(OopzHostViewers::new(push.rtc_uid.parse().unwrap_or(0)))
        }
    };
    for ev in early {
        apply_early_viewer_event(&mut viewers, ev);
    }
    match &mut viewers {
        PushViewers::Rtc(tracker) => {
            emit_viewers(&mut resolver, signaling, sink, tracker.list(), None);
        }
        PushViewers::Oopz(host) => {
            let _ = broadcast_oopz(signaling.as_ref(), req, push, host).await;
            emit_oopz_viewers(&mut resolver, signaling, sink, host);
        }
    }

    let mut refresh = tokio::time::interval(REFRESH_EVERY);
    refresh.tick().await;
    let mut oopz_tick = tokio::time::interval(OOPZ_BROADCAST_INTERVAL);
    oopz_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    oopz_tick.tick().await;
    loop {
        let is_oopz = matches!(viewers, PushViewers::Oopz(_));
        let need_renew = tokio::select! {
            _ = refresh.tick() => true,
            (list, limit) = resolver.next() => {
                sink(ShareEvent::Viewers { viewers: list, limit });
                false
            }
            _ = oopz_tick.tick(), if is_oopz => {
                if let PushViewers::Oopz(ref mut host) = viewers
                    && broadcast_oopz(signaling.as_ref(), req, push, host).await
                {
                    emit_oopz_viewers(&mut resolver, signaling, sink, host);
                }
                false
            }
            c = control.recv() => match c {
                Some(Control::Update(tier, reply)) => {
                    let r = update(signaling.as_ref(), req, tier, push).await;
                    if r.is_ok() {
                        let (width, height) = push.size;
                        sink(ShareEvent::Tier {
                            resolution: tier.resolution,
                            frame_rate: tier.frame_rate,
                            width,
                            height,
                        });
                        if let PushViewers::Oopz(ref mut host) = viewers
                            && broadcast_oopz(signaling.as_ref(), req, push, host).await
                        {
                            emit_oopz_viewers(&mut resolver, signaling, sink, host);
                        }
                    }
                    let _ = reply.send(r);
                    false
                }
                #[cfg(any(test, feature = "test-media"))]
                Some(Control::Renew(reply)) => {
                    let _ = reply.send(renew(signaling.as_ref(), req, push).await);
                    false
                }
                None => std::future::pending().await,
            },
            e = events.recv() => on_event(e, signaling, req, sink, push, &mut viewers, &mut resolver).await?,
        };
        if need_renew {
            renew(signaling.as_ref(), req, push).await?;
        }
    }
}

fn apply_early_viewer_event(viewers: &mut PushViewers, ev: Event) {
    match (viewers, ev) {
        (PushViewers::Rtc(tracker), Event::PeerJoined(uid)) => {
            let _ = tracker.join(&uid);
        }
        (PushViewers::Rtc(tracker), Event::PeerLeft(uid)) => {
            let _ = tracker.leave(&uid);
        }
        (PushViewers::Oopz(host), Event::PeerLeft(uid)) => {
            let _ = host.on_peer_left(&uid);
        }
        (PushViewers::Oopz(host), Event::DataStream { uid, data }) => {
            let _ = host.on_stream_msg(uid, &data);
        }
        _ => {}
    }
}

async fn on_event(
    e: Option<Event>,
    signaling: &Arc<dyn ShareSignaling>,
    req: &Request,
    sink: &Sink,
    push: &mut Push,
    viewers: &mut PushViewers,
    resolver: &mut ViewerResolver,
) -> AppResult<bool> {
    match e {
        Some(Event::TokenWillExpire) => return Ok(true),
        Some(Event::SizeChanged { .. }) => {
            let next = fit::fit(req.tier.resolution, push.read_source(req));
            if next != push.size {
                push.encode(next, req.tier.frame_rate).await?;
                log::info!("屏幕共享编码尺寸改为 {}x{}", next.0, next.1);
            }
        }
        Some(Event::Stats {
            kbps,
            fps,
            width,
            height,
        }) => sink(ShareEvent::Stats {
            kbps,
            fps,
            width,
            height,
        }),
        Some(Event::VideoState {
            state: VIDEO_FAILED,
            error,
        }) => return Err(AppError::Other(format!("屏幕采集已停止：{error}"))),
        Some(Event::SourceGone) => return Err(AppError::Other("共享的窗口已关闭".into())),
        Some(Event::Paused(paused)) => {
            if let Err(e) = push.call(move |l| l.pause(paused)).await {
                log::warn!("切换屏幕共享暂停状态失败：{e}");
            } else if paused {
                log::info!("共享的窗口已最小化，暂停屏幕共享");
            } else {
                log::info!("共享的窗口已恢复，继续屏幕共享");
            }
        }
        Some(Event::RoomState(code)) => match room_action(code) {
            RoomAction::Ignore => {}
            RoomAction::Renew => {
                log::warn!("分享房间报告令牌无效：{code}");
                return Ok(true);
            }
            RoomAction::End => return Err(AppError::Other(format!("分享连接已断开：{code}"))),
        },
        Some(Event::PeerJoined(uid)) => {
            if let PushViewers::Rtc(tracker) = viewers
                && tracker.join(&uid)
            {
                emit_viewers(resolver, signaling, sink, tracker.list(), None);
            }
        }
        Some(Event::PeerLeft(uid)) => match viewers {
            PushViewers::Rtc(tracker) => {
                if tracker.leave(&uid) {
                    emit_viewers(resolver, signaling, sink, tracker.list(), None);
                }
            }
            PushViewers::Oopz(host) => {
                if host.on_peer_left(&uid) {
                    let _ = broadcast_oopz(signaling.as_ref(), req, push, host).await;
                    emit_oopz_viewers(resolver, signaling, sink, host);
                }
            }
        },
        Some(Event::DataStream { uid, data }) => {
            if let PushViewers::Oopz(host) = viewers {
                match host.on_stream_msg(uid, &data) {
                    HostAction::None => {}
                    HostAction::BroadcastOnly => {
                        if broadcast_oopz(signaling.as_ref(), req, push, host).await {
                            emit_oopz_viewers(resolver, signaling, sink, host);
                        }
                    }
                    HostAction::Changed => {
                        let _ = broadcast_oopz(signaling.as_ref(), req, push, host).await;
                        emit_oopz_viewers(resolver, signaling, sink, host);
                    }
                }
            }
        }
        Some(_) => {}
        None => return Err(AppError::Other("推流已结束".into())),
    }
    Ok(false)
}
