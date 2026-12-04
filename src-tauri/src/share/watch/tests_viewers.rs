use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::super::bridge::{Vendor, Watch};
use super::super::signaling::{
    LiveGrant, RoomCredentials, ShareSignaling, Tier, ViewerInfo, WatchGrant,
};
use super::super::viewers::{OopzViewerState, PeerTracker, ViewerResolver, encode_oopz_update};
use super::pacing::RejoinOutcome;
use super::viewers::{
    WatchViewers, emit_watch_viewers, on_peers_reset, on_rejoin_outcome, on_watch_data_stream,
    on_watch_peer, on_watch_room_ready,
};
use super::{StateSink, WatchState};
use crate::error::{AppError, AppResult};

struct BlockingWatchSignaling {
    gate: tokio::sync::Notify,
}

#[async_trait::async_trait]
impl ShareSignaling for BlockingWatchSignaling {
    async fn start_live(&self, _: &str, _: &str, _: Tier, _: Vendor) -> AppResult<LiveGrant> {
        Err(AppError::Other("unused".into()))
    }

    async fn update_live(&self, _: &str, _: &str, _: Tier) -> AppResult<u64> {
        Err(AppError::Other("unused".into()))
    }

    async fn refresh_live(&self, _: &str, _: Vendor) -> AppResult<RoomCredentials> {
        Err(AppError::Other("unused".into()))
    }

    async fn start_watch(&self, _: &str, _: &str) -> AppResult<WatchGrant> {
        Err(AppError::Other("unused".into()))
    }

    async fn refresh_watch(&self, _: &str, _: &str) -> AppResult<RoomCredentials> {
        Err(AppError::Other("unused".into()))
    }

    fn cached_viewers(&self, ids: &[String]) -> (Vec<ViewerInfo>, bool) {
        let needs = ids.iter().any(|id| id == "stale-peer" || id == "300");
        let list = ids
            .iter()
            .map(|id| ViewerInfo {
                id: id.clone(),
                name: None,
                avatar: None,
            })
            .collect();
        (list, needs)
    }

    async fn resolve_viewers(&self, ids: &[String]) -> Vec<ViewerInfo> {
        self.gate.notified().await;
        ids.iter()
            .map(|id| ViewerInfo {
                id: id.clone(),
                name: Some("陈旧回包".into()),
                avatar: None,
            })
            .collect()
    }
}

type EmittedEntry = (Vec<String>, Option<u32>);

struct Env {
    sig_raw: Arc<BlockingWatchSignaling>,
    sig: Arc<dyn ShareSignaling>,
    emitted: Arc<Mutex<Vec<EmittedEntry>>>,
    state: StateSink,
    viewers: WatchViewers,
    resolver: ViewerResolver,
    held: Option<Watch>,
    leave_payload: Option<Vec<u8>>,
    oopz_retry: Option<tokio::time::Instant>,
}

impl Env {
    fn new(viewers: WatchViewers) -> Self {
        let sig_raw = Arc::new(BlockingWatchSignaling {
            gate: tokio::sync::Notify::new(),
        });
        let sig: Arc<dyn ShareSignaling> = sig_raw.clone();
        let emitted = Arc::new(Mutex::new(Vec::new()));
        let emitted_cb = emitted.clone();
        let state: StateSink = Arc::new(move |s| {
            if let WatchState::Viewers { viewers, limit } = s {
                emitted_cb
                    .lock()
                    .unwrap()
                    .push((viewers.into_iter().map(|v| v.id).collect(), limit));
            }
        });
        Self {
            sig_raw,
            sig,
            emitted,
            state,
            viewers,
            resolver: ViewerResolver::default(),
            held: None,
            leave_payload: None,
            oopz_retry: None,
        }
    }

    fn rtc_with_stale() -> Self {
        let mut tracker = PeerTracker::new(vec!["self".into(), "liver".into()]);
        assert!(tracker.join("stale-peer"));
        let mut env = Self::new(WatchViewers::Rtc {
            self_uid: "self".into(),
            tracker,
            pending_resets: 0,
            rejoining: false,
        });
        emit_watch_viewers(
            &mut env.resolver,
            &env.sig,
            &env.state,
            &["self".into(), "stale-peer".into()],
            None,
        );
        env
    }

    fn oopz_with_snapshot() -> Self {
        let mut oopz = OopzViewerState::new(200, 100);
        let _ = oopz.on_room_joined();
        let msg = encode_oopz_update(100, &[300, 200], 5);
        let upd = oopz.on_stream_msg(100, &msg, Instant::now());
        let (ids, limit) = upd.snapshot.unwrap();
        let mut env = Self::new(WatchViewers::Oopz {
            state: oopz,
            pending_resets: 0,
            rejoining: false,
        });
        emit_watch_viewers(&mut env.resolver, &env.sig, &env.state, &ids, limit);
        env.leave_payload = Some(vec![1, 2, 3]);
        env.oopz_retry = Some(tokio::time::Instant::now() + Duration::from_secs(1));
        env
    }

    fn rejoin(&mut self, outcome: RejoinOutcome) {
        on_rejoin_outcome(
            outcome,
            &mut self.viewers,
            &mut self.resolver,
            true,
            &mut self.leave_payload,
            &mut self.oopz_retry,
            &self.sig,
            &self.state,
        );
    }

    fn peers_reset(&mut self) {
        on_peers_reset(
            &mut self.viewers,
            &mut self.resolver,
            true,
            &mut self.leave_payload,
            &mut self.oopz_retry,
            &self.sig,
            &self.state,
        );
    }

    fn peer(&mut self, is_join: bool, uid: &str) {
        on_watch_peer(
            &mut self.viewers,
            &mut self.resolver,
            true,
            is_join,
            uid,
            &self.sig,
            &self.state,
        );
    }

    fn data(&mut self, uid: u32, payload: &[u8]) -> Option<Vec<u8>> {
        on_watch_data_stream(
            &mut self.viewers,
            &mut self.resolver,
            &mut self.oopz_retry,
            uid,
            payload,
            Instant::now(),
            &self.sig,
            &self.state,
        )
    }

    async fn room_ready(&mut self) {
        on_watch_room_ready(
            &mut self.viewers,
            &mut self.resolver,
            &mut self.held,
            &mut self.leave_payload,
            &mut self.oopz_retry,
            &self.sig,
            &self.state,
        )
        .await;
    }

    async fn assert_resolve_cancelled(&mut self) {
        self.sig_raw.gate.notify_waiters();
        tokio::task::yield_now().await;
        assert!(
            tokio::time::timeout(Duration::from_millis(50), self.resolver.next())
                .await
                .is_err()
        );
    }

    fn emitted(&self) -> Vec<EmittedEntry> {
        self.emitted.lock().unwrap().clone()
    }
}

#[tokio::test]
async fn peers_reset_barriers_late_peers_until_room_ready_and_cancels_resolve() {
    let mut env = Env::rtc_with_stale();
    env.peers_reset();
    env.peer(true, "late-peer");
    env.peer(false, "late-peer");
    env.assert_resolve_cancelled().await;
    env.room_ready().await;
    env.peer(true, "fresh-peer");
    assert_eq!(
        env.emitted(),
        vec![
            (vec!["self".into(), "stale-peer".into()], None),
            (vec!["self".into()], None),
            (vec!["self".into()], None),
            (vec!["self".into(), "fresh-peer".into()], None),
        ]
    );
}

#[tokio::test]
async fn rejoin_failed_oopz_blocks_stale_events_and_clears_state() {
    let mut env = Env::oopz_with_snapshot();
    env.rejoin(RejoinOutcome::Failed);
    assert!(env.leave_payload.is_none());
    assert!(env.oopz_retry.is_none());
    assert!(env.viewers.has_pending_reset());
    assert!(env.viewers.is_blocked());

    let stale_msg = encode_oopz_update(100, &[300, 200], 5);
    assert!(env.data(100, &stale_msg).is_none());
    env.room_ready().await;
    assert!(env.leave_payload.is_none());
    assert!(env.oopz_retry.is_none());
    assert!(env.viewers.has_pending_reset());

    env.peers_reset();
    assert!(!env.viewers.has_pending_reset());
    assert!(env.viewers.is_blocked());
    assert!(env.data(100, &stale_msg).is_none());
    env.assert_resolve_cancelled().await;

    assert_eq!(
        env.emitted(),
        vec![
            (vec!["300".into(), "200".into()], Some(5)),
            (Vec::new(), None),
        ]
    );
}

#[tokio::test]
async fn rejoin_failed_rtc_blocks_stale_events_and_keeps_list_empty_across_peers_reset() {
    let mut env = Env::rtc_with_stale();
    env.leave_payload = Some(vec![9]);
    env.oopz_retry = Some(tokio::time::Instant::now() + Duration::from_secs(1));
    env.rejoin(RejoinOutcome::Failed);
    assert!(env.leave_payload.is_none());
    assert!(env.oopz_retry.is_none());
    assert!(env.viewers.has_pending_reset());
    assert!(env.viewers.is_blocked());

    env.peer(true, "late-peer");
    env.room_ready().await;
    assert!(env.viewers.has_pending_reset());
    assert!(env.viewers.is_blocked());

    env.peers_reset();
    assert!(!env.viewers.has_pending_reset());
    assert!(env.viewers.is_blocked());
    env.peer(true, "after-reset");
    env.assert_resolve_cancelled().await;

    assert_eq!(
        env.emitted(),
        vec![
            (vec!["self".into(), "stale-peer".into()], None),
            (Vec::new(), None),
        ]
    );
}

#[tokio::test]
async fn rejoin_started_oopz_waits_for_peers_reset_and_new_room_ready() {
    let mut env = Env::oopz_with_snapshot();
    env.rejoin(RejoinOutcome::Started);
    assert!(env.leave_payload.is_none());
    assert!(env.oopz_retry.is_none());
    assert!(env.viewers.has_pending_reset());
    assert!(env.viewers.is_blocked());

    let stale_msg = encode_oopz_update(100, &[999], 5);
    assert!(env.data(100, &stale_msg).is_none());
    env.room_ready().await;
    assert!(env.leave_payload.is_none());
    assert!(env.oopz_retry.is_none());
    assert!(env.viewers.has_pending_reset());

    env.peers_reset();
    assert!(!env.viewers.has_pending_reset());
    assert!(env.viewers.is_blocked());
    assert!(env.data(100, &stale_msg).is_none());
    env.assert_resolve_cancelled().await;

    env.room_ready().await;
    assert!(!env.viewers.is_blocked());
    assert!(env.leave_payload.is_some());
    assert!(env.oopz_retry.is_some());

    let fresh_msg = encode_oopz_update(100, &[200, 400], 6);
    assert!(env.data(100, &fresh_msg).is_none());
    assert!(env.oopz_retry.is_none());
    assert_eq!(
        env.emitted(),
        vec![
            (vec!["300".into(), "200".into()], Some(5)),
            (vec!["200".into(), "400".into()], Some(6)),
        ]
    );
}

#[tokio::test]
async fn rejoin_started_rtc_waits_for_peers_reset_and_new_room_ready() {
    let mut env = Env::rtc_with_stale();
    env.rejoin(RejoinOutcome::Started);
    assert!(env.viewers.has_pending_reset());
    assert!(env.viewers.is_blocked());

    env.peer(true, "stale-2");
    env.room_ready().await;
    assert!(env.viewers.has_pending_reset());

    env.peers_reset();
    assert!(!env.viewers.has_pending_reset());
    assert!(env.viewers.is_blocked());
    env.peer(true, "between");
    env.assert_resolve_cancelled().await;

    env.room_ready().await;
    assert!(!env.viewers.is_blocked());
    env.peer(true, "fresh-peer");
    assert_eq!(
        env.emitted(),
        vec![
            (vec!["self".into(), "stale-peer".into()], None),
            (vec!["self".into()], None),
            (vec!["self".into()], None),
            (vec!["self".into(), "fresh-peer".into()], None),
        ]
    );
}
