use std::sync::Arc;
use std::time::Duration;

use super::super::bridge::Watch;
use super::super::signaling::{ShareSignaling, ViewerProtocol, WatchGrant};
use super::super::viewers::{
    OOPZ_JOIN_RETRY_INTERVAL, OopzViewerState, PeerTracker, ViewerResolver,
};
use super::pacing::{RejoinOutcome, call};
use super::{Request, StateSink, WatchState};

const LEAVE_SEND_TIMEOUT: Duration = Duration::from_millis(200);
const LEAVE_FLUSH_DELAY: Duration = Duration::from_millis(30);

pub(super) enum WatchViewers {
    Own,
    Rtc {
        self_uid: String,
        tracker: PeerTracker,
        pending_resets: u32,
        rejoining: bool,
    },
    Oopz {
        state: OopzViewerState,
        pending_resets: u32,
        rejoining: bool,
    },
}

impl WatchViewers {
    pub(super) fn new(
        signaling: &dyn ShareSignaling,
        req: &Request,
        cred: Option<&WatchGrant>,
    ) -> Self {
        let Some(c) = cred else {
            return Self::Own;
        };
        let rtc_uid = c.rtc_user_id.clone().unwrap_or_else(|| req.user_id.clone());
        let rtc_liver = c.rtc_liver.clone().unwrap_or_else(|| req.liver.clone());
        match signaling.viewer_protocol() {
            ViewerProtocol::RtcPeers => Self::Rtc {
                self_uid: rtc_uid.clone(),
                tracker: PeerTracker::new(vec![rtc_uid, rtc_liver]),
                pending_resets: 0,
                rejoining: false,
            },
            ViewerProtocol::OopzDataStream => Self::Oopz {
                state: OopzViewerState::new(
                    rtc_uid.parse().unwrap_or(0),
                    rtc_liver.parse().unwrap_or(0),
                ),
                pending_resets: 0,
                rejoining: false,
            },
        }
    }

    #[must_use]
    pub(super) fn has_pending_reset(&self) -> bool {
        match self {
            Self::Own => false,
            Self::Rtc { pending_resets, .. } | Self::Oopz { pending_resets, .. } => {
                *pending_resets > 0
            }
        }
    }

    #[must_use]
    pub(super) fn is_blocked(&self) -> bool {
        match self {
            Self::Own => false,
            Self::Rtc {
                pending_resets,
                rejoining,
                ..
            }
            | Self::Oopz {
                pending_resets,
                rejoining,
                ..
            } => *pending_resets > 0 || *rejoining,
        }
    }
}

pub(super) fn emit_watch_viewers(
    resolver: &mut ViewerResolver,
    signaling: &Arc<dyn ShareSignaling>,
    state: &StateSink,
    ids: &[String],
    limit: Option<u32>,
) {
    let viewers = resolver.emit(signaling, ids, limit);
    state(WatchState::Viewers { viewers, limit });
}

pub(super) async fn retire_watch(held: &mut Option<Watch>, leave_payload: &mut Option<Vec<u8>>) {
    let Some(watch) = held.take() else {
        *leave_payload = None;
        return;
    };
    let Some(payload) = leave_payload.take() else {
        super::super::start::retire(watch);
        return;
    };
    let sent = tokio::time::timeout(
        LEAVE_SEND_TIMEOUT,
        super::super::start::native(move || {
            if let Err(e) = watch.send_data(&payload) {
                log::debug!("发送 OOPZ 离开观看消息失败：{e}");
            }
            Ok(watch)
        }),
    )
    .await;
    if let Ok(Ok(watch)) = sent {
        tokio::time::sleep(LEAVE_FLUSH_DELAY).await;
        super::super::start::retire(watch);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn on_rejoin_outcome(
    outcome: RejoinOutcome,
    viewers: &mut WatchViewers,
    resolver: &mut ViewerResolver,
    joined: bool,
    leave_payload: &mut Option<Vec<u8>>,
    oopz_retry: &mut Option<tokio::time::Instant>,
    signaling: &Arc<dyn ShareSignaling>,
    state: &StateSink,
) {
    match outcome {
        RejoinOutcome::None => {}
        RejoinOutcome::Started => match viewers {
            WatchViewers::Own => {}
            WatchViewers::Rtc {
                self_uid,
                tracker,
                pending_resets,
                rejoining,
            } => {
                *pending_resets = pending_resets.saturating_add(1);
                *rejoining = true;
                resolver.cancel();
                if tracker.clear() && joined {
                    let list = tracker.list_with_self(self_uid);
                    emit_watch_viewers(resolver, signaling, state, &list, None);
                }
            }
            WatchViewers::Oopz {
                state: oopz,
                pending_resets,
                rejoining,
            } => {
                *pending_resets = pending_resets.saturating_add(1);
                *rejoining = true;
                resolver.cancel();
                oopz.clear();
                *oopz_retry = None;
                *leave_payload = None;
            }
        },
        RejoinOutcome::Failed => match viewers {
            WatchViewers::Own => {}
            WatchViewers::Rtc {
                tracker,
                pending_resets,
                rejoining,
                ..
            } => {
                *pending_resets = pending_resets.saturating_add(1);
                *rejoining = true;
                resolver.cancel();
                tracker.clear();
                *oopz_retry = None;
                *leave_payload = None;
                state(WatchState::Viewers {
                    viewers: Vec::new(),
                    limit: None,
                });
            }
            WatchViewers::Oopz {
                state: oopz,
                pending_resets,
                rejoining,
            } => {
                *pending_resets = pending_resets.saturating_add(1);
                *rejoining = true;
                resolver.cancel();
                oopz.clear();
                *oopz_retry = None;
                *leave_payload = None;
                state(WatchState::Viewers {
                    viewers: Vec::new(),
                    limit: None,
                });
            }
        },
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn on_peers_reset(
    viewers: &mut WatchViewers,
    resolver: &mut ViewerResolver,
    joined: bool,
    leave_payload: &mut Option<Vec<u8>>,
    oopz_retry: &mut Option<tokio::time::Instant>,
    signaling: &Arc<dyn ShareSignaling>,
    state: &StateSink,
) {
    match viewers {
        WatchViewers::Own => {}
        WatchViewers::Rtc {
            self_uid,
            tracker,
            pending_resets,
            rejoining,
        } => {
            if *pending_resets > 0 {
                *pending_resets -= 1;
                return;
            }
            resolver.cancel();
            *rejoining = true;
            if tracker.clear() && joined {
                let list = tracker.list_with_self(self_uid);
                emit_watch_viewers(resolver, signaling, state, &list, None);
            }
        }
        WatchViewers::Oopz {
            state: oopz,
            pending_resets,
            rejoining,
        } => {
            if *pending_resets > 0 {
                *pending_resets -= 1;
                return;
            }
            resolver.cancel();
            *rejoining = true;
            oopz.clear();
            *oopz_retry = None;
            *leave_payload = None;
        }
    }
}

pub(super) fn on_watch_peer(
    viewers: &mut WatchViewers,
    resolver: &mut ViewerResolver,
    joined: bool,
    is_join: bool,
    uid: &str,
    signaling: &Arc<dyn ShareSignaling>,
    state: &StateSink,
) {
    if viewers.is_blocked() {
        return;
    }
    if let WatchViewers::Rtc {
        self_uid, tracker, ..
    } = viewers
    {
        let changed = if is_join {
            tracker.join(uid)
        } else {
            tracker.leave(uid)
        };
        if changed && joined {
            let list = tracker.list_with_self(self_uid);
            emit_watch_viewers(resolver, signaling, state, &list, None);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn on_watch_data_stream(
    viewers: &mut WatchViewers,
    resolver: &mut ViewerResolver,
    oopz_retry: &mut Option<tokio::time::Instant>,
    uid: u32,
    data: &[u8],
    now: std::time::Instant,
    signaling: &Arc<dyn ShareSignaling>,
    state: &StateSink,
) -> Option<Vec<u8>> {
    if viewers.is_blocked() {
        return None;
    }
    let WatchViewers::Oopz { state: oopz, .. } = viewers else {
        return None;
    };
    let update = oopz.on_stream_msg(uid, data, now);
    if !oopz.needs_retry() {
        *oopz_retry = None;
    }
    if let Some((ids, limit)) = update.snapshot {
        emit_watch_viewers(resolver, signaling, state, &ids, limit);
    }
    update.rejoin_payload
}

pub(super) async fn on_watch_room_ready(
    viewers: &mut WatchViewers,
    resolver: &mut ViewerResolver,
    held: &mut Option<Watch>,
    leave_payload: &mut Option<Vec<u8>>,
    oopz_retry: &mut Option<tokio::time::Instant>,
    signaling: &Arc<dyn ShareSignaling>,
    state: &StateSink,
) {
    if viewers.has_pending_reset() {
        return;
    }
    match viewers {
        WatchViewers::Own => {}
        WatchViewers::Rtc {
            self_uid,
            tracker,
            rejoining,
            ..
        } => {
            *rejoining = false;
            let list = tracker.list_with_self(self_uid);
            emit_watch_viewers(resolver, signaling, state, &list, None);
        }
        WatchViewers::Oopz {
            state: oopz,
            rejoining,
            ..
        } => {
            *rejoining = false;
            if !oopz.enabled() {
                return;
            }
            *leave_payload = Some(oopz.encode_leave());
            let payload = oopz.on_room_joined();
            if let Err(e) = call(held, move |w| w.send_data(&payload)).await {
                log::debug!("发送 OOPZ 加入观看消息失败：{e}");
            }
            *oopz_retry = oopz
                .needs_retry()
                .then(|| tokio::time::Instant::now() + OOPZ_JOIN_RETRY_INTERVAL);
        }
    }
}
