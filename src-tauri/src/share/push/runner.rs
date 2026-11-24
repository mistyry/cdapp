use std::time::Duration;

use tokio::sync::{mpsc, oneshot};

use super::super::bridge::Event;
use super::super::fit;
use super::super::signaling::ShareSignaling;
use super::driver::{
    Push, RoomAction, VIDEO_FAILED, begin, renew, room_action, stop_remote, update,
};
use super::recovery::{MAX_RESUMES, Resumes, until_voice_ends};
use super::{Control, Rebuilt, Request, ShareEvent, Sink, VoiceEnded};
use crate::error::{AppError, AppResult};

const REFRESH_EVERY: Duration = Duration::from_secs(12 * 3600);

#[allow(clippy::too_many_arguments)]
pub(super) async fn run(
    signaling: &dyn ShareSignaling,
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
            () = stop_remote(signaling, req, push) => {}
        }
        let go = resumes
            .recover(e, &mut rebuilt, &mut voice, &mut stop, |e, n| {
                log::warn!(
                    "语音重建期间屏幕共享中断：{e}；等待语音恢复后重新开播 {n}/{MAX_RESUMES}"
                );
            })
            .await?;
        if !go {
            return Ok(());
        }
    }
}

async fn live(
    signaling: &dyn ShareSignaling,
    req: &mut Request,
    control: &mut mpsc::UnboundedReceiver<Control>,
    sink: &Sink,
    push: &mut Push,
) -> AppResult<()> {
    let mut events = begin(signaling, req, push).await?;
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

    let mut refresh = tokio::time::interval(REFRESH_EVERY);
    refresh.tick().await;
    loop {
        let need_renew = tokio::select! {
            _ = refresh.tick() => true,
            c = control.recv() => match c {
                Some(Control::Update(tier, reply)) => {
                    let r = update(signaling, req, tier, push).await;
                    if r.is_ok() {
                        let (width, height) = push.size;
                        sink(ShareEvent::Tier {
                            resolution: tier.resolution,
                            frame_rate: tier.frame_rate,
                            width,
                            height,
                        });
                    }
                    let _ = reply.send(r);
                    false
                }
                #[cfg(any(test, feature = "test-media"))]
                Some(Control::Renew(reply)) => {
                    let _ = reply.send(renew(signaling, req, push).await);
                    false
                }
                None => std::future::pending().await,
            },
            e = events.recv() => on_event(e, req, sink, push).await?,
        };
        if need_renew {
            renew(signaling, req, push).await?;
        }
    }
}

async fn on_event(
    e: Option<Event>,
    req: &Request,
    sink: &Sink,
    push: &mut Push,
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
        Some(_) => {}
        None => return Err(AppError::Other("推流已结束".into())),
    }
    Ok(false)
}
