use std::time::Duration;

use tokio::sync::mpsc;

use super::super::bridge::{self, BridgeError, Event, Live, LiveParams, Vendor};
use super::super::fit;
use super::super::loopback::Loopback;
use super::super::signaling::{ShareSignaling, Tier};
use super::Request;
use super::recovery::{clear_live_vendor, set_live_vendor};
use crate::error::{AppError, AppResult};

const READY_TIMEOUT: Duration = Duration::from_secs(15);
pub(super) const STOP_REMOTE_TIMEOUT: Duration = Duration::from_secs(3);
const VIDEO_CAPTURING: i32 = 1;
pub(super) const VIDEO_FAILED: i32 = 3;
const TOKEN_ERRORS: [i32; 4] = [-1000, -1010, -10008, -10009];

#[derive(Debug, PartialEq, Eq)]
pub(super) enum RoomAction {
    Ignore,
    Renew,
    End,
}

pub(super) fn room_action(code: i32) -> RoomAction {
    if code >= 0 {
        RoomAction::Ignore
    } else if TOKEN_ERRORS.contains(&code) {
        RoomAction::Renew
    } else {
        RoomAction::End
    }
}

#[derive(Default)]
pub(super) struct Push {
    pub(super) live: Option<Live>,
    pub(super) sound: Option<Loopback>,
    pub(super) size: (u32, u32),
    pub(super) source: (u32, u32),
    pub(super) kbps: u32,
    pub(super) vendor: Vendor,
    pub(super) rtc_uid: String,
    pub(super) owner: Option<u64>,
    pub(super) started: bool,
}

impl Push {
    pub(super) fn read_source(&mut self, req: &Request) -> (u32, u32) {
        if let Some(s) = super::super::source::size(req.source_kind, req.source_id) {
            self.source = s;
        }
        self.source
    }

    pub(super) async fn call<T: Send + 'static>(
        &mut self,
        f: impl FnOnce(&Live) -> Result<T, BridgeError> + Send + 'static,
    ) -> AppResult<T> {
        let live = self
            .live
            .take()
            .ok_or_else(|| AppError::Other("推流已结束".into()))?;
        let (result, live) = super::super::start::native(move || Ok((f(&live), live))).await?;
        self.live = Some(live);
        result.map_err(|e| AppError::Other(e.to_string()))
    }

    pub(super) async fn encode(&mut self, size: (u32, u32), fps: u32) -> AppResult<()> {
        let (width, height, kbps) = (size.0, size.1, self.kbps);
        self.call(move |l| l.encoder(width, height, fps, kbps))
            .await?;
        self.size = size;
        Ok(())
    }
}

pub(super) fn release(push: &mut Push) {
    let (sound, live) = (push.sound.take(), push.live.take());
    if let Some(owner) = push.owner.take() {
        clear_live_vendor(owner);
    }
    if let Some(sound) = &sound {
        sound.stop();
    }
    super::super::start::retire((sound, live));
}

pub(super) async fn stop_remote(signaling: &dyn ShareSignaling, req: &Request, push: &mut Push) {
    let started = std::mem::take(&mut push.started);
    release(push);
    if !started {
        return;
    }
    match tokio::time::timeout(
        STOP_REMOTE_TIMEOUT,
        signaling.stop_live(&req.channel_id, &req.user_id),
    )
    .await
    {
        Ok(Ok(())) => {}
        Ok(Err(e)) => log::warn!("通知停止屏幕共享失败：{e}"),
        Err(_) => log::warn!("通知停止屏幕共享超时"),
    }
}

pub(super) async fn fetch_renew_token(
    signaling: &dyn ShareSignaling,
    req: &Request,
    vendor: Vendor,
) -> AppResult<String> {
    Ok(signaling.refresh_live(&req.channel_id, vendor).await?.token)
}

pub(super) async fn renew(
    signaling: &dyn ShareSignaling,
    req: &Request,
    push: &mut Push,
) -> AppResult<()> {
    let token = fetch_renew_token(signaling, req, push.vendor).await?;
    push.call(move |l| l.token(&token)).await?;
    log::info!("屏幕共享令牌已续期");
    Ok(())
}

pub(super) async fn fetch_update_kbps(
    signaling: &dyn ShareSignaling,
    req: &Request,
    tier: Tier,
) -> AppResult<u32> {
    Ok(fit::kbps(
        signaling
            .update_live(&req.channel_id, &req.user_id, tier)
            .await?,
    ))
}

pub(super) async fn update(
    signaling: &dyn ShareSignaling,
    req: &mut Request,
    tier: Tier,
    push: &mut Push,
) -> AppResult<()> {
    push.kbps = fetch_update_kbps(signaling, req, tier).await?;
    let source = push.read_source(req);
    push.encode(fit::fit(tier.resolution, source), tier.frame_rate)
        .await?;
    req.tier = tier;
    log::info!(
        "屏幕共享改档：{}p {} 帧，源 {}x{}，编码 {}x{} {} kbps",
        tier.resolution,
        tier.frame_rate,
        source.0,
        source.1,
        push.size.0,
        push.size.1,
        push.kbps
    );
    Ok(())
}

pub(super) fn keep_early_event(e: Event) -> Option<Event> {
    match e {
        Event::PeerJoined(_) | Event::PeerLeft(_) | Event::DataStream { .. } => Some(e),
        _ => None,
    }
}

pub(super) async fn begin(
    signaling: &dyn ShareSignaling,
    req: &Request,
    push: &mut Push,
) -> AppResult<(mpsc::UnboundedReceiver<Event>, Vec<Event>)> {
    let got = signaling
        .start_live(&req.channel_id, &req.user_id, req.tier, req.vendor)
        .await?;
    push.started = true;
    let vendor = got.vendor;
    let cred = got.credentials;
    let rtc_uid = got.rtc_user_id.unwrap_or_else(|| req.user_id.clone());
    if vendor == Vendor::Agora {
        super::super::agora_sdk::sync().await;
        if !super::super::agora_sdk::ready() {
            return Err(AppError::Other("Agora 分享组件不可用".into()));
        }
    }
    push.vendor = vendor;
    push.rtc_uid.clone_from(&rtc_uid);
    log::info!("推流厂商：{vendor:?}");
    push.kbps = fit::kbps(got.max_bitrate);
    push.size = fit::tier_box(req.tier.resolution);
    let (tx, mut events) = mpsc::unbounded_channel();
    let (r, kbps, (width, height)) = (req.clone(), push.kbps, push.size);
    let live = super::super::start::native(move || {
        Live::start(
            vendor,
            &LiveParams {
                app_id: &cred.app_id,
                room: &cred.channel_name,
                uid: &rtc_uid,
                token: &cred.token,
                source_kind: r.source_kind,
                source_id: r.source_id,
                width,
                height,
                frame_rate: r.tier.frame_rate,
                max_kbps: kbps,
                audio: r.audio,
            },
            tx,
        )
        .map_err(|e| AppError::Other(e.to_string()))
    })
    .await?;
    push.live = Some(live);

    let mut joined = false;
    let mut frame = None;
    let mut early = Vec::new();
    let deadline = tokio::time::sleep(READY_TIMEOUT);
    tokio::pin!(deadline);
    while !joined || frame.is_none() {
        tokio::select! {
            () = &mut deadline => return Err(AppError::Other("屏幕共享启动超时".into())),
            e = events.recv() => match e {
                Some(Event::RoomState(0)) => joined = true,
                Some(Event::RoomState(code)) if room_action(code) != RoomAction::Ignore => {
                    return Err(AppError::Other(format!("进入分享房间失败：{code}")));
                }
                Some(Event::FirstFrame { width, height }) => frame = Some((width, height)),
                Some(Event::VideoState { state: VIDEO_CAPTURING, .. }) if vendor == Vendor::Agora => {
                    frame.get_or_insert((0, 0));
                }
                Some(Event::VideoState { state: VIDEO_FAILED, error }) => {
                    return Err(AppError::Other(format!("屏幕采集失败：{error}")));
                }
                Some(ev) => {
                    if let Some(kept) = keep_early_event(ev) {
                        early.push(kept);
                    }
                }
                None => return Err(AppError::Other("推流已结束".into())),
            }
        }
    }
    push.source = frame.unwrap_or_default();
    let source = push.read_source(req);
    push.encode(fit::fit(req.tier.resolution, source), req.tier.frame_rate)
        .await?;
    push.call(Live::publish).await?;
    push.owner = Some(set_live_vendor(Some(vendor)));
    if req.audio {
        push.sound = Some(Loopback::start(req.audio_scope(), move |pcm| {
            if let Err(e) = bridge::push_audio(vendor, pcm)
                && e != BridgeError::State
            {
                log::debug!("屏幕声音推送失败：{e}");
            }
        }));
    }
    Ok((events, early))
}
