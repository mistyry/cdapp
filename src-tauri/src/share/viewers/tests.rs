use super::*;

#[test]
fn encodes_and_decodes_oopz_messages() {
    let join = encode_oopz_join(1001, 2002);
    assert_eq!(
        decode_oopz_stream_msg(&join),
        Some(OopzStreamMsg::Join {
            target_pid: 1001,
            sender_pid: 2002,
        })
    );
    let leave = encode_oopz_leave(1001, 2002);
    assert_eq!(
        decode_oopz_stream_msg(&leave),
        Some(OopzStreamMsg::Leave {
            target_pid: 1001,
            sender_pid: 2002,
        })
    );
    let update = encode_oopz_update(1001, &[2002, 3003], 0);
    assert_eq!(
        decode_oopz_stream_msg(&update),
        Some(OopzStreamMsg::Update {
            target_pid: -1,
            sender_pid: 1001,
            viewer_pids: vec![2002, 3003],
            max_limited_audience: 20,
        })
    );
    let update_with_limit = encode_oopz_update(1001, &[2002], 5);
    assert_eq!(
        decode_oopz_stream_msg(&update_with_limit),
        Some(OopzStreamMsg::Update {
            target_pid: -1,
            sender_pid: 1001,
            viewer_pids: vec![2002],
            max_limited_audience: 5,
        })
    );
}

#[test]
fn wire_max_audience_never_emits_zero_or_smaller_than_list() {
    assert_eq!(wire_max_audience(0, 0), 20);
    assert_eq!(wire_max_audience(5, 0), 20);
    assert_eq!(wire_max_audience(25, 0), 25);
    assert_eq!(wire_max_audience(3, 12), 12);
}

#[test]
fn decodes_stringified_numbers_and_rejects_malformed() {
    let raw = br#"{"messageType":"3","targetPid":"-1","senderPid":"1001","currentUseCommonIds":["2002",3003,0,"bad"],"maxLimitedAudience":"15"}"#;
    assert_eq!(
        decode_oopz_stream_msg(raw),
        Some(OopzStreamMsg::Update {
            target_pid: -1,
            sender_pid: 1001,
            viewer_pids: vec![2002, 3003],
            max_limited_audience: 15,
        })
    );
    assert_eq!(decode_oopz_stream_msg(b"not-json"), None);
    assert_eq!(
        decode_oopz_stream_msg(br#"{"messageType":1,"targetPid":1,"senderPid":0}"#),
        None
    );
    assert_eq!(
        decode_oopz_stream_msg(br#"{"messageType":9,"targetPid":1,"senderPid":2}"#),
        None
    );
}

#[test]
fn peer_tracker_dedups_excludes_and_preserves_order() {
    let mut t = PeerTracker::new(vec!["self".into(), "liver".into()]);
    assert!(!t.join(""));
    assert!(!t.join("self"));
    assert!(!t.join("liver"));
    assert!(t.join("u1"));
    assert!(!t.join("u1"));
    assert!(t.join("u2"));
    assert_eq!(t.list(), &["u1".to_owned(), "u2".to_owned()]);
    assert_eq!(
        t.list_with_self("self"),
        vec!["self".to_owned(), "u1".to_owned(), "u2".to_owned()]
    );
    assert!(t.leave("u1"));
    assert!(!t.leave("u1"));
    assert_eq!(t.list(), &["u2".to_owned()]);
    assert!(t.clear());
    assert!(!t.clear());
    assert_eq!(t.list(), &[] as &[String]);
}

#[test]
fn oopz_host_tracks_join_leave_peer_offline_sender_check_and_limit() {
    let mut h = OopzHostViewers::new(100);
    assert_eq!(
        h.on_stream_msg(200, &encode_oopz_join(999, 200)),
        HostAction::None
    );
    assert_eq!(
        h.on_stream_msg(100, &encode_oopz_join(100, 100)),
        HostAction::None
    );
    assert_eq!(
        h.on_stream_msg(999, &encode_oopz_join(100, 200)),
        HostAction::None
    );
    assert_eq!(
        h.on_stream_msg(200, &encode_oopz_join(100, 200)),
        HostAction::Changed
    );
    assert_eq!(
        h.on_stream_msg(200, &encode_oopz_join(100, 200)),
        HostAction::BroadcastOnly
    );
    assert_eq!(
        h.on_stream_msg(300, &encode_oopz_join(100, 300)),
        HostAction::Changed
    );
    assert_eq!(h.pid_strings(), vec!["200".to_owned(), "300".to_owned()]);
    assert_eq!(
        h.on_stream_msg(999, &encode_oopz_leave(100, 200)),
        HostAction::None
    );
    assert_eq!(
        h.on_stream_msg(200, &encode_oopz_leave(100, 200)),
        HostAction::Changed
    );
    assert_eq!(
        h.on_stream_msg(200, &encode_oopz_leave(100, 200)),
        HostAction::None
    );
    assert!(h.on_peer_left("300"));
    assert!(!h.on_peer_left("300"));
    assert!(!h.on_peer_left("abc"));
    assert_eq!(h.pid_strings(), Vec::<String>::new());

    assert_eq!(h.effective_limit(), Some(20));
    assert!(h.sync_limit(0));
    assert_eq!(h.effective_limit(), Some(20));
    assert!(!h.sync_limit(0));
    assert!(h.sync_limit(3));
    assert_eq!(h.effective_limit(), Some(3));
    assert!(!h.sync_limit(3));
    assert!(h.sync_limit(0));
    assert_eq!(h.effective_limit(), Some(20));

    for i in 1..=21u64 {
        let pid = 1000 + i;
        assert_eq!(
            h.on_stream_msg(u32::try_from(pid).unwrap(), &encode_oopz_join(100, pid)),
            HostAction::Changed
        );
    }
    assert!(h.sync_limit(0));
    assert_eq!(h.effective_limit(), Some(21));
    assert!(h.sync_limit(5));
    assert_eq!(h.effective_limit(), Some(5));
}

#[test]
fn oopz_viewer_retries_validates_sender_and_keeps_full_list_above_limit() {
    let mut v = OopzViewerState::new(200, 100);
    let t0 = Instant::now();
    assert!(v.enabled());
    let first = v.on_room_joined();
    assert_eq!(
        decode_oopz_stream_msg(&first),
        Some(OopzStreamMsg::Join {
            target_pid: 100,
            sender_pid: 200,
        })
    );
    assert!(v.needs_retry());
    for _ in 0..8 {
        assert!(v.next_retry().is_some());
        assert!(v.needs_retry());
    }
    assert!(v.next_retry().is_some());
    assert!(!v.needs_retry());
    assert!(v.next_retry().is_none());

    let _ = v.on_room_joined();
    assert!(v.needs_retry());
    assert_eq!(
        v.on_stream_msg(999, &encode_oopz_update(999, &[200], 5), t0),
        OopzViewerUpdate::default()
    );
    assert_eq!(
        v.on_stream_msg(999, &encode_oopz_update(100, &[200], 5), t0),
        OopzViewerUpdate::default()
    );
    let msg = encode_oopz_update(100, &[100, 300, 400, 300, 500, 200], 2);
    assert_eq!(
        v.on_stream_msg(100, &msg, t0),
        OopzViewerUpdate {
            snapshot: Some((
                vec![
                    "300".to_owned(),
                    "400".to_owned(),
                    "500".to_owned(),
                    "200".to_owned(),
                ],
                Some(2),
            )),
            rejoin_payload: None,
        }
    );
    assert!(v.is_acked());
    assert!(!v.needs_retry());
    assert!(v.next_retry().is_none());
    assert_eq!(v.on_stream_msg(100, &msg, t0), OopzViewerUpdate::default());

    let _ = v.on_room_joined();
    assert!(!v.is_acked());
    assert!(v.needs_retry());
    assert_eq!(
        v.on_stream_msg(100, &msg, t0),
        OopzViewerUpdate {
            snapshot: Some((
                vec![
                    "300".to_owned(),
                    "400".to_owned(),
                    "500".to_owned(),
                    "200".to_owned(),
                ],
                Some(2),
            )),
            rejoin_payload: None,
        }
    );
    assert!(v.is_acked());
}

#[test]
fn oopz_viewer_rejoins_with_cooldown_and_cap_after_slow_start_or_host_reset() {
    let mut v = OopzViewerState::new(200, 100);
    let t0 = Instant::now();
    let without_self = encode_oopz_update(100, &[300], 5);
    let with_self = encode_oopz_update(100, &[300, 200], 5);
    let expected_join = encode_oopz_join(100, 200);

    let _ = v.on_room_joined();
    let during_fast = v.on_stream_msg(100, &without_self, t0);
    assert_eq!(
        during_fast.snapshot,
        Some((vec!["300".to_owned()], Some(5)))
    );
    assert_eq!(during_fast.rejoin_payload, None);

    while v.next_retry().is_some() {}
    assert!(!v.needs_retry());

    let t1 = t0 + Duration::from_secs(3);
    let first = v.on_stream_msg(100, &without_self, t1);
    assert_eq!(first.snapshot, None);
    assert_eq!(
        first.rejoin_payload.as_deref(),
        Some(expected_join.as_slice())
    );

    let too_soon = v.on_stream_msg(100, &without_self, t1 + Duration::from_secs(2));
    assert_eq!(too_soon, OopzViewerUpdate::default());

    for i in 1..OOPZ_REJOIN_MAX_ATTEMPTS {
        let ts = t1 + OOPZ_REJOIN_COOLDOWN * u32::from(i);
        let upd = v.on_stream_msg(100, &without_self, ts);
        assert_eq!(upd.snapshot, None);
        assert_eq!(
            upd.rejoin_payload.as_deref(),
            Some(expected_join.as_slice())
        );
    }

    let capped = v.on_stream_msg(
        100,
        &without_self,
        t1 + OOPZ_REJOIN_COOLDOWN * u32::from(OOPZ_REJOIN_MAX_ATTEMPTS),
    );
    assert_eq!(capped, OopzViewerUpdate::default());

    let t_ack = t1 + Duration::from_secs(30);
    let acked = v.on_stream_msg(100, &with_self, t_ack);
    assert!(v.is_acked());
    assert_eq!(acked.rejoin_payload, None);
    assert_eq!(
        acked.snapshot,
        Some((vec!["300".to_owned(), "200".to_owned()], Some(5)))
    );

    let t_drop = t_ack + Duration::from_secs(1);
    let dropped = v.on_stream_msg(100, &without_self, t_drop);
    assert!(!v.is_acked());
    assert!(!v.needs_retry());
    assert_eq!(dropped.snapshot, Some((vec!["300".to_owned()], Some(5))));
    assert_eq!(
        dropped.rejoin_payload.as_deref(),
        Some(expected_join.as_slice())
    );

    let _ = v.on_room_joined();
    let quick_ack = v.on_stream_msg(100, &with_self, t_drop + Duration::from_secs(1));
    assert!(v.is_acked());
    assert_eq!(quick_ack.rejoin_payload, None);
    let lost_after_quick_ack = v.on_stream_msg(100, &without_self, t_drop + Duration::from_secs(2));
    assert!(!v.is_acked());
    assert!(!v.needs_retry());
    assert_eq!(
        lost_after_quick_ack.rejoin_payload.as_deref(),
        Some(expected_join.as_slice())
    );
}

#[cfg(windows)]
mod resolver_tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use tokio::sync::Notify;

    use super::*;
    use crate::error::{AppError, AppResult};
    use crate::share::bridge::Vendor;
    use crate::share::signaling::{LiveGrant, RoomCredentials, Tier, WatchGrant};

    struct HangingSignaling {
        started: AtomicUsize,
        aborted: AtomicUsize,
        started_tx: Notify,
        aborted_tx: Notify,
    }

    struct AbortProbe<'a>(&'a HangingSignaling);

    impl Drop for AbortProbe<'_> {
        fn drop(&mut self) {
            self.0.aborted.fetch_add(1, Ordering::SeqCst);
            self.0.aborted_tx.notify_one();
        }
    }

    #[async_trait::async_trait]
    impl ShareSignaling for HangingSignaling {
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
            let list = ids
                .iter()
                .map(|id| ViewerInfo {
                    id: id.clone(),
                    name: None,
                    avatar: None,
                })
                .collect();
            (list, true)
        }

        async fn resolve_viewers(&self, _: &[String]) -> Vec<ViewerInfo> {
            let _probe = AbortProbe(self);
            self.started.fetch_add(1, Ordering::SeqCst);
            self.started_tx.notify_one();
            std::future::pending::<Vec<ViewerInfo>>().await
        }
    }

    async fn wait_count(counter: &AtomicUsize, notify: &Notify, target: usize) {
        tokio::time::timeout(Duration::from_secs(2), async {
            while counter.load(Ordering::SeqCst) < target {
                notify.notified().await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn viewer_resolver_aborts_old_task_on_override_cancel_and_drop() {
        let raw = Arc::new(HangingSignaling {
            started: AtomicUsize::new(0),
            aborted: AtomicUsize::new(0),
            started_tx: Notify::new(),
            aborted_tx: Notify::new(),
        });
        let sig: Arc<dyn ShareSignaling> = raw.clone();
        let mut resolver = ViewerResolver::default();

        let _ = resolver.emit(&sig, &["100".into()], None);
        wait_count(&raw.started, &raw.started_tx, 1).await;
        assert_eq!(raw.aborted.load(Ordering::SeqCst), 0);

        let _ = resolver.emit(&sig, &["200".into()], None);
        wait_count(&raw.aborted, &raw.aborted_tx, 1).await;
        wait_count(&raw.started, &raw.started_tx, 2).await;

        resolver.cancel();
        wait_count(&raw.aborted, &raw.aborted_tx, 2).await;

        let _ = resolver.emit(&sig, &["300".into()], None);
        wait_count(&raw.started, &raw.started_tx, 3).await;
        drop(resolver);
        wait_count(&raw.aborted, &raw.aborted_tx, 3).await;
    }
}
