use std::sync::{Arc, Mutex};

use super::denoise::{
    DenoisePlan, apply_denoise_auth_with, plan_denoise, refresh_denoise_auth, set_denoise_with,
    set_peer_denoise_with, still_wants_agora,
};
use super::ops::leave_voice_slot;
use super::prefs::AnyAccountGuard;
use crate::audio::denoise::{Mode, TEST_LOCK};
use crate::commands::{AppState, VoiceSlot, VoiceState};
use crate::error::AppError;
use crate::oopz::auth::{OopzCredential, OopzSession};
use crate::platform::Platform;
use crate::voice::MicPrefs;

#[test]
fn denoise_plan_uses_agora_when_any_account_logged_in_and_falls_back_otherwise() {
    assert_eq!(
        plan_denoise(false, true, Mode::Agora),
        DenoisePlan::FallbackRnnoise
    );
    assert_eq!(plan_denoise(true, true, Mode::Agora), DenoisePlan::UseAgora);
    assert_eq!(plan_denoise(false, true, Mode::Rnnoise), DenoisePlan::None);
    assert_eq!(plan_denoise(true, true, Mode::Rnnoise), DenoisePlan::None);
    assert_eq!(plan_denoise(false, false, Mode::Agora), DenoisePlan::None);
    assert_eq!(plan_denoise(true, false, Mode::Agora), DenoisePlan::None);
}

#[test]
fn mic_test_guard_accepts_either_platform_and_rejects_logged_out() {
    let state = Mutex::new(AppState::default());
    assert!(matches!(
        AnyAccountGuard::capture(&state),
        Err(AppError::NotLoggedIn)
    ));

    state.lock().unwrap().oopz = Some(OopzSession {
        cred: OopzCredential {
            uid: "o1".into(),
            signature: "sig".into(),
            device_id: "dev".into(),
            ..Default::default()
        },
    });
    let oopz_guard = AnyAccountGuard::capture(&state).unwrap();
    assert!(oopz_guard.matches(&state).unwrap());

    state.lock().unwrap().oopz = None;
    assert!(!oopz_guard.matches(&state).unwrap());

    state.lock().unwrap().token = Some("k1".into());
    let kook_guard = AnyAccountGuard::capture(&state).unwrap();
    assert!(kook_guard.matches(&state).unwrap());
    state.lock().unwrap().token = Some("k2".into());
    assert!(!kook_guard.matches(&state).unwrap());
}

#[tokio::test]
async fn voice_set_denoise_ignores_stale_sequence_after_newer_switch() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Notify;

    let _g = TEST_LOCK.lock().await;
    let state = Mutex::new(AppState {
        token: Some("k1".into()),
        ..AppState::default()
    });
    let voice = VoiceState::default();
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let persist_calls = AtomicUsize::new(0);

    let e = entered.clone();
    let r = release.clone();
    let first = set_denoise_with(
        true,
        Some(Mode::Agora),
        &state,
        &voice,
        || async move {
            e.notify_one();
            r.notified().await;
            Ok(())
        },
        |_| {},
        |_| {
            persist_calls.fetch_add(1, Ordering::SeqCst);
        },
    );
    let second = async {
        entered.notified().await;
        set_denoise_with(
            false,
            Some(Mode::Rnnoise),
            &state,
            &voice,
            || async { Ok(()) },
            |_| {},
            |_| {
                persist_calls.fetch_add(1, Ordering::SeqCst);
            },
        )
        .await
        .unwrap();
        release.notify_one();
    };

    let (first_res, ()) = tokio::join!(first, second);
    assert!(!first_res.unwrap());

    let slot = voice.0.lock().await;
    assert_eq!(slot.denoise.mode(), Mode::Rnnoise);
    assert!(!slot.denoise.on());
    assert_eq!(slot.denoise_seq, 2);
    assert_eq!(persist_calls.load(Ordering::SeqCst), 1);
}

#[test]
fn still_wants_agora_checks_mode_and_active_targets() {
    let mut slot = VoiceSlot::default();
    slot.denoise.set_mode(Mode::Agora);
    assert!(!still_wants_agora(&slot));

    slot.denoise.set(true);
    assert!(still_wants_agora(&slot));

    slot.denoise.set_mode(Mode::Rnnoise);
    assert!(!still_wants_agora(&slot));

    slot.denoise.set(false);
    slot.denoise.set_mode(Mode::Agora);
    slot.denoised.insert("peer-1".into());
    assert!(still_wants_agora(&slot));
}

fn spawn_test_voice_session(platform: Platform) -> crate::voice::VoiceSession {
    crate::voice::VoiceSession::spawn(
        platform,
        "c1".into(),
        1,
        Arc::new(|_| {}),
        MicPrefs::default(),
        |mut ctl, _sink, _prefs| async move {
            while let Some(c) = ctl.recv().await {
                if matches!(c, crate::voice::Ctl::Leave) {
                    break;
                }
            }
        },
    )
}

#[tokio::test]
async fn voice_leave_scoped_by_platform_preserves_other_session_and_leaves_target() {
    let mut slot = VoiceSlot {
        session: Some(spawn_test_voice_session(Platform::Kook)),
        latest: 1,
        ..VoiceSlot::default()
    };
    slot.talk.set(true);

    let (stop_share, old) = leave_voice_slot(&mut slot, Some(2), Some(Platform::Oopz));
    assert!(!stop_share);
    assert!(old.is_none());
    assert_eq!(
        slot.session.as_ref().map(|s| s.platform),
        Some(Platform::Kook)
    );
    assert!(slot.talk.open());
    assert_eq!(slot.latest, 1);

    let (stop_share, old) = leave_voice_slot(&mut slot, Some(3), Some(Platform::Kook));
    assert!(stop_share);
    assert!(slot.session.is_none());
    assert!(!slot.talk.open());
    assert_eq!(slot.latest, 3);
    old.unwrap().leave().await;

    slot.session = Some(spawn_test_voice_session(Platform::Oopz));
    slot.talk.set(true);
    let (stop_share, old) = leave_voice_slot(&mut slot, Some(4), Some(Platform::Oopz));
    assert!(stop_share);
    assert!(slot.session.is_none());
    assert!(!slot.talk.open());
    assert_eq!(slot.latest, 4);
    old.unwrap().leave().await;

    slot.session = Some(spawn_test_voice_session(Platform::Kook));
    let (stop_share, old) = leave_voice_slot(&mut slot, Some(5), None);
    assert!(stop_share);
    assert!(slot.session.is_none());
    assert_eq!(slot.latest, 5);
    old.unwrap().leave().await;

    let (stop_share, old) = leave_voice_slot(&mut slot, Some(6), Some(Platform::Oopz));
    assert!(!stop_share);
    assert!(old.is_none());
    assert_eq!(slot.latest, 6);
}

#[test]
fn apply_denoise_auth_authorizes_logged_in_and_falls_back_when_logged_out() {
    let _g = TEST_LOCK.blocking_lock();
    let state = Mutex::new(AppState::default());
    crate::audio::denoise::set_authorized(true);
    let logged = refresh_denoise_auth(&state);
    assert!(!logged);
    assert!(!crate::audio::denoise::is_authorized());
    let mut fallback = None;
    let mut ensured = false;
    apply_denoise_auth_with(
        logged,
        true,
        Mode::Agora,
        || ensured = true,
        |reason| fallback = Some(reason.to_owned()),
    );
    assert!(!ensured);
    assert_eq!(fallback.as_deref(), Some("未登录账号"));

    state.lock().unwrap().oopz = Some(OopzSession {
        cred: OopzCredential {
            uid: "o1".into(),
            signature: "sig".into(),
            device_id: "dev".into(),
            ..Default::default()
        },
    });
    let logged = refresh_denoise_auth(&state);
    assert!(logged);
    assert!(crate::audio::denoise::is_authorized());
    let mut fallback = None;
    let mut ensured = false;
    apply_denoise_auth_with(
        logged,
        true,
        Mode::Agora,
        || ensured = true,
        |reason| fallback = Some(reason.to_owned()),
    );
    assert!(ensured);
    assert!(fallback.is_none());
}

#[tokio::test]
async fn peer_denoise_allows_oopz_only_and_kook_only_and_falls_back_when_logged_out() {
    let _g = TEST_LOCK.lock().await;
    let state = Mutex::new(AppState {
        oopz: Some(OopzSession {
            cred: OopzCredential {
                uid: "o1".into(),
                signature: "sig".into(),
                device_id: "dev".into(),
                ..Default::default()
            },
        }),
        ..AppState::default()
    });
    let voice = VoiceState::default();
    {
        let mut slot = voice.0.lock().await;
        slot.denoise.set_mode(Mode::Agora);
        slot.session = Some(spawn_test_voice_session(Platform::Oopz));
    }

    let mut ensured = false;
    let mut fallback = None;
    set_peer_denoise_with(
        "peer-1".into(),
        true,
        &state,
        &voice,
        || ensured = true,
        |reason| fallback = Some(reason.to_owned()),
    )
    .await
    .unwrap();
    assert!(ensured);
    assert!(crate::audio::denoise::is_authorized());
    assert!(fallback.is_none());

    let session = voice.0.lock().await.session.take().unwrap();
    session.leave().await;

    state.lock().unwrap().oopz = None;
    let mut ensured = false;
    let mut fallback = None;
    set_peer_denoise_with(
        "peer-2".into(),
        true,
        &state,
        &voice,
        || ensured = true,
        |reason| fallback = Some(reason.to_owned()),
    )
    .await
    .unwrap();
    assert!(!ensured);
    assert!(!crate::audio::denoise::is_authorized());
    assert_eq!(fallback.as_deref(), Some("未登录账号"));

    state.lock().unwrap().token = Some("k1".into());
    let mut slot = voice.0.lock().await;
    slot.session = Some(spawn_test_voice_session(Platform::Kook));
    drop(slot);
    let mut ensured = false;
    let mut fallback = None;
    set_peer_denoise_with(
        "peer-3".into(),
        true,
        &state,
        &voice,
        || ensured = true,
        |reason| fallback = Some(reason.to_owned()),
    )
    .await
    .unwrap();
    assert!(ensured);
    assert!(crate::audio::denoise::is_authorized());
    assert!(fallback.is_none());

    let session = voice.0.lock().await.session.take().unwrap();
    session.leave().await;
}

#[tokio::test]
async fn switching_denoise_mode_with_active_peer_denoise_authorizes_oopz_and_kook() {
    let _g = TEST_LOCK.lock().await;
    let state = Mutex::new(AppState {
        oopz: Some(OopzSession {
            cred: OopzCredential {
                uid: "o1".into(),
                signature: "sig".into(),
                device_id: "dev".into(),
                ..Default::default()
            },
        }),
        ..AppState::default()
    });
    let voice = VoiceState::default();
    {
        let mut slot = voice.0.lock().await;
        slot.denoise.set(false);
        slot.denoise.set_mode(Mode::Rnnoise);
        slot.denoised.insert("peer-1".into());
        slot.session = Some(spawn_test_voice_session(Platform::Oopz));
    }

    let ensured = Arc::new(Mutex::new(false));
    let ensured_cb = ensured.clone();
    let mut fallback = None;
    let committed_agora = set_denoise_with(
        false,
        Some(Mode::Agora),
        &state,
        &voice,
        move || {
            let e = ensured_cb.clone();
            async move {
                *e.lock().unwrap() = true;
                Ok(())
            }
        },
        |reason| fallback = Some(reason.to_owned()),
        |_| {},
    )
    .await
    .unwrap();
    assert!(committed_agora);
    assert!(*ensured.lock().unwrap());
    assert!(crate::audio::denoise::is_authorized());
    assert!(fallback.is_none());

    let session = voice.0.lock().await.session.take().unwrap();
    session.leave().await;

    state.lock().unwrap().oopz = None;
    let ensured = Arc::new(Mutex::new(false));
    let ensured_cb = ensured.clone();
    let mut fallback = None;
    let committed_agora = set_denoise_with(
        false,
        Some(Mode::Agora),
        &state,
        &voice,
        move || {
            let e = ensured_cb.clone();
            async move {
                *e.lock().unwrap() = true;
                Ok(())
            }
        },
        |reason| fallback = Some(reason.to_owned()),
        |_| {},
    )
    .await
    .unwrap();
    assert!(!committed_agora);
    assert!(!*ensured.lock().unwrap());
    assert!(!crate::audio::denoise::is_authorized());
    assert_eq!(fallback.as_deref(), Some("未登录账号"));
}
