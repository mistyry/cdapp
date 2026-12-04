use super::{
    AppError, AppState, Mutex, VoiceSlot, reset, resolve_platform, resolve_platform_for_channel,
    resolve_platform_for_dm, resolve_platform_for_guild, resolve_platform_for_message,
    resolve_platform_for_user,
};

#[test]
fn push_to_talk_starts_with_closed_gate_and_round_trips() {
    let p = crate::audio::store::AudioPrefs {
        push_to_talk: true,
        ..Default::default()
    };
    let slot = VoiceSlot::from_prefs(&p);
    assert!(slot.push_to_talk);
    assert!(!slot.talk.open());
    assert!(slot.prefs().push_to_talk);
    let slot = VoiceSlot::from_prefs(&crate::audio::store::AudioPrefs::default());
    assert!(slot.talk.open());
}

#[test]
fn reset_stops_gateway_and_clears_token_preserving_oopz() {
    let _g = crate::audio::denoise::TEST_LOCK.blocking_lock();
    crate::audio::denoise::set_authorized(true);
    let (tx, rx) = tokio::sync::watch::channel(false);
    let mut s = AppState {
        token: Some("t".into()),
        session_id: Some("s".into()),
        gateway_stop: Some(tx),
        gateway_gen: 7,
        oopz: Some(crate::oopz::auth::OopzSession {
            cred: crate::oopz::auth::OopzCredential {
                uid: "u".into(),
                signature: "sig".into(),
                device_id: "dev".into(),
                ..Default::default()
            },
        }),
        oopz_device_id: Some("dev".into()),
        oopz_gen: 3,
        ..AppState::default()
    };
    reset(&mut s);
    assert!(*rx.borrow());
    assert!(s.token.is_none());
    assert!(s.session_id.is_none());
    assert!(s.gateway_stop.is_none());
    assert_eq!(s.gateway_gen, 7);
    assert_eq!(s.oopz.as_ref().map(|o| o.cred.uid.as_str()), Some("u"));
    assert_eq!(s.oopz_device_id.as_deref(), Some("dev"));
    assert_eq!(s.oopz_gen, 3);
    assert!(crate::audio::denoise::is_authorized());

    s.oopz = None;
    reset(&mut s);
    assert!(!crate::audio::denoise::is_authorized());
}

#[test]
fn logout_resets_account_volumes() {
    let mut slot = VoiceSlot::default();
    slot.volumes.insert("u1".into(), 0);
    slot.master = Some(30);
    slot.output = Some("dev".into());
    slot.reset_account();
    assert!(slot.volumes.is_empty());
    assert_eq!(slot.master, Some(30));
    assert_eq!(slot.output.as_deref(), Some("dev"));
}

#[test]
fn stale_voice_join_is_rejected_after_newer_leave_or_join() {
    let mut slot = VoiceSlot::default();
    slot.note_leave(Some(2));
    assert!(!slot.admit_join(1));
    assert!(slot.admit_join(4));
    assert!(!slot.admit_join(3));
    slot.note_leave(None);
    assert!(slot.admit_join(5));
}

#[test]
fn mic_test_stop_and_reset_invalidate_pending_starts() {
    let mut slot = VoiceSlot::default();
    assert!(slot.admit_test(Some(11)));
    let pending = slot.test_generation;
    assert!(slot.admit_test(Some(12)));
    slot.stop_test();
    assert_ne!(slot.test_generation, pending);
    assert!(!slot.admit_test(Some(11)));
    assert!(slot.admit_test(Some(13)));
    let pending = slot.test_generation;
    slot.reset_account();
    assert_ne!(slot.test_generation, pending);
}

#[tokio::test]
async fn active_platform_tracks_live_session() {
    let mut slot = VoiceSlot::default();
    assert_eq!(slot.active_platform(), crate::platform::Platform::Kook);
    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
    let session = crate::voice::VoiceSession::spawn(
        crate::platform::Platform::Oopz,
        "c".into(),
        1,
        std::sync::Arc::new(|_| {}),
        crate::voice::MicPrefs::default(),
        |_ctl, _sink, _prefs| async move {
            let _ = done_rx.await;
        },
    );
    let ended = session.ended();
    slot.session = Some(session);
    assert_eq!(slot.active_platform(), crate::platform::Platform::Oopz);
    done_tx.send(()).unwrap();
    ended.wait().await;
    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        while slot.session.as_ref().is_some_and(|s| !s.is_finished()) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(slot.active_platform(), crate::platform::Platform::Kook);
}

#[test]
fn resolve_platform_routes_single_and_dual_accounts_by_context() {
    use crate::oopz::auth::{OopzCredential, OopzSession};
    use crate::oopz::cache::CachedMessage;
    use crate::platform::{MessageContext, Platform};

    let s = Mutex::new(AppState::default());
    assert!(matches!(
        resolve_platform(&s, None),
        Err(AppError::NotLoggedIn)
    ));

    {
        let mut g = s.lock().unwrap();
        g.oopz = Some(OopzSession {
            cred: OopzCredential {
                uid: "u1".into(),
                signature: "sig".into(),
                device_id: "dev".into(),
                ..Default::default()
            },
        });
    }
    assert_eq!(resolve_platform(&s, None).unwrap(), Platform::Oopz);

    {
        let mut g = s.lock().unwrap();
        g.token = Some("t1".into());
        g.active_platform = Some(Platform::Kook);
        g.oopz_cache.set_areas(vec!["01AREA".into()]);
        g.oopz_cache.record_channels(
            "01AREA",
            &[crate::platform::Channel {
                id: "01CHAN".into(),
                name: "text".into(),
                kind: crate::platform::ChannelKind::Text,
                raw_type: 1,
                parent_id: None,
                level: 0,
                limit: 0,
                overwrites: Vec::new(),
                user_overwrites: Vec::new(),
                has_password: false,
                permission_sync: false,
                users: Vec::new(),
                preview: String::new(),
                secret: false,
                home: false,
                temp: false,
                raw_kind: String::new(),
                topic: String::new(),
                slow_mode: 0,
                slow_mode_reply: 0,
                voice_quality: String::new(),
                default_layout: 0,
                sort_order: 0,
                is_private: false,
                oopz_access: None,
            }],
            true,
        );
        g.oopz_cache.remember_message(
            "m1",
            CachedMessage {
                area_id: "01AREA".into(),
                channel_id: "01CHAN".into(),
                raw_timestamp: "1700000000000000".into(),
                person: "u1".into(),
                is_dm: false,
                target_uid: String::new(),
            },
        );
        g.oopz_cache.remember_dm_target("dm01", "peer1");
    }
    assert_eq!(resolve_platform(&s, None).unwrap(), Platform::Kook);
    assert_eq!(
        resolve_platform(&s, Some(Platform::Oopz)).unwrap(),
        Platform::Oopz
    );
    assert_eq!(
        resolve_platform_for_guild(&s, "01AREA", None).unwrap(),
        Platform::Oopz
    );
    assert_eq!(
        resolve_platform_for_guild(&s, "123456", None).unwrap(),
        Platform::Kook
    );
    assert_eq!(
        resolve_platform_for_channel(&s, "01CHAN", None).unwrap(),
        Platform::Oopz
    );
    assert_eq!(
        resolve_platform_for_message(&s, "m1", &MessageContext::default(), None).unwrap(),
        Platform::Oopz
    );
    assert_eq!(
        resolve_platform_for_dm(&s, Some("dm01"), None, None, None).unwrap(),
        Platform::Oopz
    );
}

#[test]
fn resolve_platform_for_user_routes_by_guild_user_and_explicit() {
    use crate::oopz::auth::{OopzCredential, OopzSession};
    use crate::platform::Platform;

    let s = Mutex::new(AppState {
        token: Some("t1".into()),
        active_platform: Some(Platform::Kook),
        oopz: Some(OopzSession {
            cred: OopzCredential {
                uid: "u1".into(),
                signature: "sig".into(),
                device_id: "dev".into(),
                ..Default::default()
            },
        }),
        ..AppState::default()
    });
    s.lock()
        .unwrap()
        .oopz_cache
        .set_areas(vec!["01AREA".into()]);

    assert_eq!(
        resolve_platform_for_user(&s, "1009115759", Some("3671191068723083"), None).unwrap(),
        Platform::Kook
    );
    assert_eq!(
        resolve_platform_for_user(&s, "9f5f0908ee7f4e67a98b687174645d23", Some("01AREA"), None)
            .unwrap(),
        Platform::Oopz
    );
    assert_eq!(
        resolve_platform_for_user(&s, "9f5f0908ee7f4e67a98b687174645d23", None, None).unwrap(),
        Platform::Oopz
    );
    assert_eq!(
        resolve_platform_for_user(&s, "1009115759", None, None).unwrap(),
        Platform::Kook
    );
    assert_eq!(
        resolve_platform_for_user(&s, "1009115759", None, Some(Platform::Oopz)).unwrap(),
        Platform::Oopz
    );
    assert_eq!(
        resolve_platform_for_user(&s, " 9f5f0908ee7f4e67a98b687174645d23 ", Some("  "), None)
            .unwrap(),
        Platform::Oopz
    );
    assert_eq!(
        resolve_platform_for_user(&s, " 1009115759 ", Some(" 01AREA "), None).unwrap(),
        Platform::Oopz
    );
}

#[test]
fn gateway_status_and_session_expired_serialize_platform() {
    let ready = serde_json::to_value(super::GatewayStatus::Ready {
        platform: crate::platform::Platform::Oopz,
        kind: crate::platform::ReadyKind::New,
    })
    .unwrap();
    assert_eq!(ready["state"], "ready");
    assert_eq!(ready["platform"], "oopz");
    assert_eq!(ready["kind"], "new");

    let disc = serde_json::to_value(super::GatewayStatus::Disconnected {
        platform: crate::platform::Platform::Kook,
        reason: "lost".into(),
        retry_in_ms: 1000,
    })
    .unwrap();
    assert_eq!(disc["state"], "disconnected");
    assert_eq!(disc["platform"], "kook");
    assert_eq!(disc["retry_in_ms"], 1000);

    let exp = serde_json::to_value(super::SessionExpired {
        platform: crate::platform::Platform::Oopz,
        message: "expired".into(),
    })
    .unwrap();
    assert_eq!(exp["platform"], "oopz");
    assert_eq!(exp["message"], "expired");
}

#[tokio::test]
async fn wake_voice_slot_only_wakes_matching_platform() {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
    let session = crate::voice::VoiceSession::spawn(
        crate::platform::Platform::Kook,
        "c1".into(),
        1,
        std::sync::Arc::new(|_| {}),
        crate::voice::MicPrefs::default(),
        move |mut ctl, _sink, _prefs| async move {
            let mut done_rx = done_rx;
            loop {
                tokio::select! {
                    _ = &mut done_rx => break,
                    item = ctl.recv() => {
                        let Some(item) = item else { break };
                        let _ = tx.send(item);
                    }
                }
            }
        },
    );
    let slot = VoiceSlot {
        session: Some(session),
        ..VoiceSlot::default()
    };

    super::wake_voice_slot(&slot, crate::platform::Platform::Oopz);
    tokio::task::yield_now().await;
    assert!(rx.try_recv().is_err());

    super::wake_voice_slot(&slot, crate::platform::Platform::Kook);
    let msg = tokio::time::timeout(std::time::Duration::from_secs(1), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(msg, crate::voice::Ctl::Wake));

    let _ = done_tx.send(());
    if let Some(s) = slot.session {
        s.leave().await;
    }
}

#[test]
fn expire_invokes_on_kook_expired_after_unlock_and_reset_preserves_callback() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let _g = crate::audio::denoise::TEST_LOCK.blocking_lock();
    let hits = Arc::new(AtomicUsize::new(0));
    let state = Arc::new(Mutex::new(AppState {
        token: Some("tok1".into()),
        ..AppState::default()
    }));
    let state_cb = Arc::clone(&state);
    let hits_cb = Arc::clone(&hits);
    state.lock().unwrap().on_kook_expired = Some(Arc::new(move || {
        let guard = state_cb.lock().unwrap();
        assert!(guard.token.is_none());
        hits_cb.fetch_add(1, Ordering::SeqCst);
    }));

    {
        let mut s = state.lock().unwrap();
        reset(&mut s);
        assert!(s.on_kook_expired.is_some());
        s.token = Some("tok1".into());
    }

    assert!(!super::expire(&state, "wrong"));
    assert_eq!(hits.load(Ordering::SeqCst), 0);

    assert!(super::expire(&state, "tok1"));
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert!(state.lock().unwrap().on_kook_expired.is_some());

    state.lock().unwrap().token = Some("tok2".into());
    assert!(super::expire(&state, "tok2"));
    assert_eq!(hits.load(Ordering::SeqCst), 2);
}
