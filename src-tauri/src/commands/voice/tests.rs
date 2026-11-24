use std::sync::{Arc, Mutex};

use super::denoise::{
    DenoisePlan, apply_denoise_prefetch_with, plan_denoise, set_denoise_with, set_peer_denoise_with,
};
use super::ops::leave_voice_slot;
use super::prefs::AnyAccountGuard;
use crate::audio::denoise::Mode;
use crate::commands::tests::LICENSE_SERIAL;
use crate::commands::{AppState, VoiceSlot, VoiceState};
use crate::error::AppError;
use crate::oopz::auth::{OopzCredential, OopzSession};
use crate::platform::Platform;
use crate::voice::MicPrefs;

#[test]
fn denoise_plan_falls_back_to_rnnoise_when_kook_not_logged_in() {
    assert_eq!(
        plan_denoise(false, Platform::Kook, true, Mode::Kook),
        DenoisePlan::FallbackRnnoise
    );
    assert_eq!(
        plan_denoise(true, Platform::Oopz, true, Mode::Kook),
        DenoisePlan::FallbackRnnoise
    );
    assert_eq!(
        plan_denoise(true, Platform::Kook, true, Mode::Kook),
        DenoisePlan::EnsureKook
    );
    assert_eq!(
        plan_denoise(false, Platform::Kook, true, Mode::Rnnoise),
        DenoisePlan::None
    );
    assert_eq!(
        plan_denoise(false, Platform::Kook, false, Mode::Kook),
        DenoisePlan::None
    );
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
        Some(Mode::Kook),
        &state,
        &voice,
        |_| async move {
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
            |_| async { Ok(()) },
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
    first_res.unwrap();

    let slot = voice.0.lock().await;
    assert_eq!(slot.denoise.mode(), Mode::Rnnoise);
    assert!(!slot.denoise.on());
    assert_eq!(slot.denoise_seq, 2);
    assert_eq!(persist_calls.load(Ordering::SeqCst), 1);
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
fn apply_denoise_prefetch_clears_license_and_emits_fallback_for_oopz() {
    let _g = LICENSE_SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    crate::audio::denoise::set_license(Some("cert".into()));
    let mut fallback = None;
    let mut prefetched = false;
    apply_denoise_prefetch_with(
        true,
        Platform::Oopz,
        true,
        Mode::Kook,
        |_| prefetched = true,
        |reason| fallback = Some(reason.to_owned()),
    );
    assert!(!prefetched);
    assert!(!crate::audio::denoise::has_license());
    assert_eq!(fallback.as_deref(), Some("当前平台不支持 KOOK 降噪"));

    crate::audio::denoise::set_license(Some("cert".into()));
    let mut fallback = None;
    apply_denoise_prefetch_with(
        false,
        Platform::Oopz,
        true,
        Mode::Kook,
        |_| prefetched = true,
        |reason| fallback = Some(reason.to_owned()),
    );
    assert!(!prefetched);
    assert!(!crate::audio::denoise::has_license());
    assert_eq!(fallback.as_deref(), Some("未登录 KOOK"));

    let mut ensured = None;
    let mut fallback = None;
    apply_denoise_prefetch_with(
        true,
        Platform::Kook,
        true,
        Mode::Kook,
        |mode| ensured = Some(mode),
        |reason| fallback = Some(reason.to_owned()),
    );
    assert_eq!(ensured, Some(Mode::Kook));
    assert!(fallback.is_none());
}

#[test]
fn peer_denoise_during_oopz_clears_license_and_emits_fallback() {
    let _g = LICENSE_SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            crate::audio::denoise::set_license(Some("cert".into()));
            let state = Mutex::new(AppState {
                token: Some("k1".into()),
                ..AppState::default()
            });
            let voice = VoiceState::default();
            {
                let mut slot = voice.0.lock().await;
                slot.denoise.set_mode(Mode::Kook);
                slot.session = Some(spawn_test_voice_session(Platform::Oopz));
            }

            let mut ensured = None;
            let mut fallback = None;
            set_peer_denoise_with(
                "peer-1".into(),
                true,
                &state,
                &voice,
                |p, m| ensured = Some((p, m)),
                |reason| fallback = Some(reason.to_owned()),
            )
            .await
            .unwrap();
            assert!(ensured.is_none());
            assert!(!crate::audio::denoise::has_license());
            assert_eq!(fallback.as_deref(), Some("当前平台不支持 KOOK 降噪"));

            let session = voice.0.lock().await.session.take().unwrap();
            session.leave().await;

            let mut slot = voice.0.lock().await;
            slot.session = Some(spawn_test_voice_session(Platform::Kook));
            drop(slot);
            let mut ensured = None;
            let mut fallback = None;
            set_peer_denoise_with(
                "peer-2".into(),
                true,
                &state,
                &voice,
                |p, m| ensured = Some((p, m)),
                |reason| fallback = Some(reason.to_owned()),
            )
            .await
            .unwrap();
            assert_eq!(ensured, Some((Platform::Kook, Mode::Kook)));
            assert!(fallback.is_none());

            let session = voice.0.lock().await.session.take().unwrap();
            session.leave().await;
        });
}

#[test]
fn switching_denoise_mode_with_active_peer_denoise_respects_platform_plan() {
    let _g = LICENSE_SERIAL
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            crate::audio::denoise::set_license(Some("cert".into()));
            let state = Mutex::new(AppState {
                token: Some("k1".into()),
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

            let ensured = Arc::new(Mutex::new(None));
            let ensured_cb = ensured.clone();
            let mut fallback = None;
            set_denoise_with(
                false,
                Some(Mode::Kook),
                &state,
                &voice,
                move |m| {
                    let e = ensured_cb.clone();
                    async move {
                        *e.lock().unwrap() = Some(m);
                        Ok(())
                    }
                },
                |reason| fallback = Some(reason.to_owned()),
                |_| {},
            )
            .await
            .unwrap();
            assert!(ensured.lock().unwrap().is_none());
            assert!(!crate::audio::denoise::has_license());
            assert_eq!(fallback.as_deref(), Some("当前平台不支持 KOOK 降噪"));

            let session = voice.0.lock().await.session.take().unwrap();
            session.leave().await;

            {
                let mut slot = voice.0.lock().await;
                slot.denoise.set_mode(Mode::Rnnoise);
                slot.session = Some(spawn_test_voice_session(Platform::Kook));
            }
            let ensured = Arc::new(Mutex::new(None));
            let ensured_cb = ensured.clone();
            let mut fallback = None;
            set_denoise_with(
                false,
                Some(Mode::Kook),
                &state,
                &voice,
                move |m| {
                    let e = ensured_cb.clone();
                    async move {
                        *e.lock().unwrap() = Some(m);
                        Ok(())
                    }
                },
                |reason| fallback = Some(reason.to_owned()),
                |_| {},
            )
            .await
            .unwrap();
            assert_eq!(*ensured.lock().unwrap(), Some(Mode::Kook));
            assert!(fallback.is_none());

            let session = voice.0.lock().await.session.take().unwrap();
            session.leave().await;
        });
}
