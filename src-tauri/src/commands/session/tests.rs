use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::super::{AppState, VoiceSlot, VoiceState, lock, reset};
use super::kook::{finish_qr_poll_with, take_platform_voice_on_logout};
use super::oopz::{
    OopzRestore, oopz_restore_serialized, oopz_restore_with, resolve_oopz_profile_with,
    shared_oopz_device_id_with, validate_phone,
};
use crate::error::{AppError, AppResult};
use crate::kook::auth::QrStatus;
use crate::oopz::api::OopzProfile;
use crate::oopz::auth::{OopzCredential, OopzSession, RestoreOutcome};

async fn stop_test_if_logged_out(state: &Mutex<AppState>, voice: &VoiceState) -> AppResult<()> {
    let mut slot = voice.0.lock().await;
    let s = lock(state)?;
    if s.token.is_none() && s.oopz.is_none() {
        slot.stop_test();
    }
    Ok(())
}

#[test]
fn phone_validation_checks_country_code_and_digits() {
    assert_eq!(
        validate_phone(" 13800138000 ", "+86").unwrap(),
        ("13800138000".into(), "+86".into())
    );
    assert!(validate_phone("23800138000", "+86").is_err());
    assert!(validate_phone("1380013800", "+86").is_err());
    assert!(validate_phone("1380013800a", "+86").is_err());
    assert_eq!(
        validate_phone("91234567", "+852").unwrap(),
        ("91234567".into(), "+852".into())
    );
    assert!(validate_phone("12345", "+852").is_err());
    assert!(validate_phone("91234567", "852").is_err());
}

#[test]
fn shared_oopz_device_id_reuses_pending_id_and_resets() {
    let state = Mutex::new(AppState::default());
    let first = shared_oopz_device_id_with(&state, || None).unwrap();
    let second = shared_oopz_device_id_with(&state, || Some("other".into())).unwrap();
    assert_eq!(first, second);
    assert_eq!(
        state.lock().unwrap().oopz_device_id.as_deref(),
        Some(first.as_str())
    );

    state.lock().unwrap().oopz_device_id = None;
    let loaded = shared_oopz_device_id_with(&state, || Some("disk-id".into())).unwrap();
    assert_eq!(loaded, "disk-id");
}

#[tokio::test]
async fn finish_qr_poll_validates_me_before_persisting_token() {
    let _g = crate::audio::denoise::TEST_LOCK.lock().await;
    let state = Mutex::new(AppState::default());
    let saved = Mutex::new(Vec::<String>::new());

    let unauth_calls = AtomicUsize::new(0);
    let err = finish_qr_poll_with(
        &state,
        QrStatus::Confirmed { me: None },
        Some("bad-tok".into()),
        |_| {
            unauth_calls.fetch_add(1, Ordering::SeqCst);
            async { Err(AppError::Unauthorized("无效".into())) }
        },
        |tok| {
            saved.lock().unwrap().push(tok.to_owned());
            Ok(())
        },
    )
    .await
    .unwrap_err();
    assert_eq!(unauth_calls.load(Ordering::SeqCst), 1);
    assert!(matches!(err, AppError::Unauthorized(_)));
    assert!(saved.lock().unwrap().is_empty());
    assert!(state.lock().unwrap().token.is_none());

    let transient_calls = AtomicUsize::new(0);
    let err_transient = finish_qr_poll_with(
        &state,
        QrStatus::Confirmed { me: None },
        Some("bad-transient".into()),
        |_| {
            transient_calls.fetch_add(1, Ordering::SeqCst);
            async {
                Err(AppError::Api {
                    code: 500,
                    message: "down".into(),
                })
            }
        },
        |tok| {
            saved.lock().unwrap().push(tok.to_owned());
            Ok(())
        },
    )
    .await
    .unwrap_err();
    assert_eq!(transient_calls.load(Ordering::SeqCst), 2);
    assert!(matches!(err_transient, AppError::Api { code: 500, .. }));
    assert!(saved.lock().unwrap().is_empty());
    assert!(state.lock().unwrap().token.is_none());

    let retry_ok_calls = AtomicUsize::new(0);
    let status = finish_qr_poll_with(
        &state,
        QrStatus::Confirmed { me: None },
        Some("good-tok".into()),
        |_| {
            let n = retry_ok_calls.fetch_add(1, Ordering::SeqCst);
            async move {
                if n == 0 {
                    Err(AppError::Api {
                        code: 502,
                        message: "busy".into(),
                    })
                } else {
                    Ok(serde_json::json!({ "id": "42", "username": "kook" }))
                }
            }
        },
        |tok| {
            saved.lock().unwrap().push(tok.to_owned());
            Ok(())
        },
    )
    .await
    .unwrap();
    assert_eq!(retry_ok_calls.load(Ordering::SeqCst), 2);
    assert!(matches!(
        status,
        QrStatus::Confirmed { me: Some(ref m) } if m["id"] == "42"
    ));
    assert_eq!(saved.lock().unwrap().as_slice(), ["good-tok"]);
    assert_eq!(state.lock().unwrap().token.as_deref(), Some("good-tok"));
    assert_eq!(state.lock().unwrap().gate.me.as_deref(), Some("42"));
}

#[tokio::test]
async fn resolve_oopz_profile_retries_transient_error_and_rejects_unauthorized() {
    let calls = AtomicUsize::new(0);
    let recovered = resolve_oopz_profile_with("u1", || {
        let n = calls.fetch_add(1, Ordering::SeqCst);
        async move {
            if n == 0 {
                Err(AppError::Api {
                    code: 500,
                    message: "busy".into(),
                })
            } else {
                Ok(OopzProfile {
                    uid: "u1".into(),
                    pid: "9".into(),
                    name: "oopzer".into(),
                    avatar: String::new(),
                })
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(recovered.name, "oopzer");

    let calls_fallback = AtomicUsize::new(0);
    let fallback = resolve_oopz_profile_with("u2", || {
        calls_fallback.fetch_add(1, Ordering::SeqCst);
        async {
            Err(AppError::Api {
                code: 502,
                message: "down".into(),
            })
        }
    })
    .await
    .unwrap();
    assert_eq!(calls_fallback.load(Ordering::SeqCst), 2);
    assert_eq!(fallback.uid, "u2");
    assert_eq!(fallback.name, "OOPZ 账号");

    let calls_unauth = AtomicUsize::new(0);
    let err = resolve_oopz_profile_with("u3", || {
        calls_unauth.fetch_add(1, Ordering::SeqCst);
        async { Err(AppError::Unauthorized("凭据无效".into())) }
    })
    .await
    .unwrap_err();
    assert_eq!(calls_unauth.load(Ordering::SeqCst), 1);
    assert!(matches!(err, AppError::Unauthorized(_)));
}

#[tokio::test]
async fn oopz_restore_persists_refreshed_cred_on_transient_failure_and_clears_unauthorized() {
    let _g = crate::audio::denoise::TEST_LOCK.lock().await;
    let cred = OopzCredential {
        uid: "u1".into(),
        signature: "old-sig".into(),
        device_id: "dev1".into(),
        ..Default::default()
    };
    let refreshed = OopzCredential {
        signature: "new-sig".into(),
        ..cred.clone()
    };
    let disk = Mutex::new(Some(cred.clone()));
    let state = Mutex::new(AppState::default());

    let err = oopz_restore_with(
        &state,
        || Ok(disk.lock().unwrap().clone()),
        |c| {
            *disk.lock().unwrap() = Some(c.clone());
            Ok(())
        },
        || {
            *disk.lock().unwrap() = None;
            Ok(())
        },
        |_| {
            let refreshed = refreshed.clone();
            async move {
                RestoreOutcome {
                    refreshed: Some(refreshed),
                    result: Err(AppError::Api {
                        code: 502,
                        message: "transient".into(),
                    }),
                }
            }
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, AppError::Api { code: 502, .. }));
    assert_eq!(
        disk.lock().unwrap().as_ref().map(|c| c.signature.as_str()),
        Some("new-sig")
    );
    assert!(state.lock().unwrap().oopz.is_none());

    let disk_unauth = Mutex::new(Some(cred));
    let expired = oopz_restore_with(
        &state,
        || Ok(disk_unauth.lock().unwrap().clone()),
        |_| Ok(()),
        || {
            *disk_unauth.lock().unwrap() = None;
            Ok(())
        },
        |_| async {
            RestoreOutcome {
                refreshed: None,
                result: Err(AppError::Unauthorized("账号已被禁用".into())),
            }
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        expired,
        OopzRestore::Expired { ref message } if message == "账号已被禁用"
    ));
    assert!(disk_unauth.lock().unwrap().is_none());
}

#[tokio::test]
async fn oopz_restore_ignores_superseded_result() {
    let _g = crate::audio::denoise::TEST_LOCK.lock().await;
    let cred = OopzCredential {
        uid: "u1".into(),
        signature: "old-sig".into(),
        device_id: "dev1".into(),
        ..Default::default()
    };
    let refreshed = OopzCredential {
        signature: "new-sig".into(),
        ..cred.clone()
    };
    let newer = OopzCredential {
        signature: "newer-login".into(),
        ..cred.clone()
    };
    let disk_sup = Mutex::new(Some(cred));
    let state_sup = Mutex::new(AppState::default());
    let sup_res = oopz_restore_with(
        &state_sup,
        || Ok(disk_sup.lock().unwrap().clone()),
        |c| {
            *disk_sup.lock().unwrap() = Some(c.clone());
            Ok(())
        },
        || Ok(()),
        |_| {
            let mut s = state_sup.lock().unwrap();
            s.oopz_gen = s.oopz_gen.wrapping_add(1);
            s.oopz = Some(OopzSession {
                cred: newer.clone(),
            });
            *disk_sup.lock().unwrap() = Some(newer.clone());
            async {
                RestoreOutcome {
                    refreshed: Some(refreshed),
                    result: Ok((
                        OopzCredential::default(),
                        OopzProfile {
                            uid: "stale".into(),
                            pid: String::new(),
                            name: "stale".into(),
                            avatar: String::new(),
                        },
                    )),
                }
            }
        },
    )
    .await
    .unwrap();
    assert!(matches!(sup_res, OopzRestore::None));
    assert_eq!(
        disk_sup
            .lock()
            .unwrap()
            .as_ref()
            .map(|c| c.signature.as_str()),
        Some("newer-login")
    );
}

#[tokio::test]
async fn stop_test_if_logged_out_only_stops_when_all_platforms_logged_out() {
    let voice = VoiceState::default();
    let state = Mutex::new(AppState::default());

    assert!(voice.0.lock().await.admit_test(Some(1)));
    let gen_with_kook = voice.0.lock().await.test_generation;
    state.lock().unwrap().token = Some("k".into());
    stop_test_if_logged_out(&state, &voice).await.unwrap();
    assert_eq!(voice.0.lock().await.test_generation, gen_with_kook);

    state.lock().unwrap().token = None;
    stop_test_if_logged_out(&state, &voice).await.unwrap();
    assert_ne!(voice.0.lock().await.test_generation, gen_with_kook);
}

#[tokio::test]
async fn oopz_restore_serialized_serializes_concurrent_restores() {
    let _g = crate::audio::denoise::TEST_LOCK.lock().await;
    let restore_lock = tokio::sync::Mutex::new(());
    let initial = OopzCredential {
        uid: "u1".into(),
        signature: "sig-0".into(),
        device_id: "dev1".into(),
        ..Default::default()
    };
    let rotated = OopzCredential {
        signature: "sig-1".into(),
        ..initial.clone()
    };
    let disk = Mutex::new(Some(initial));
    let state = Mutex::new(AppState::default());
    let active = AtomicUsize::new(0);
    let max_active = AtomicUsize::new(0);
    let seen_sigs = Mutex::new(Vec::<String>::new());

    let run_one = || {
        oopz_restore_serialized(
            &restore_lock,
            &state,
            || Ok(disk.lock().unwrap().clone()),
            |c| {
                *disk.lock().unwrap() = Some(c.clone());
                Ok(())
            },
            || Ok(()),
            |cred| {
                let rotated = rotated.clone();
                let active = &active;
                let max_active = &max_active;
                let seen_sigs = &seen_sigs;
                async move {
                    let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
                    max_active.fetch_max(cur, Ordering::SeqCst);
                    seen_sigs.lock().unwrap().push(cred.signature.clone());
                    tokio::time::sleep(std::time::Duration::from_millis(15)).await;
                    active.fetch_sub(1, Ordering::SeqCst);
                    let next = if cred.signature == "sig-0" {
                        rotated
                    } else {
                        cred
                    };
                    RestoreOutcome {
                        refreshed: Some(next.clone()),
                        result: Ok((
                            next,
                            OopzProfile {
                                uid: "u1".into(),
                                pid: "9".into(),
                                name: "oopzer".into(),
                                avatar: String::new(),
                            },
                        )),
                    }
                }
            },
        )
    };

    let (r1, r2) = tokio::join!(run_one(), run_one());
    assert!(matches!(r1.unwrap(), OopzRestore::Ready { .. }));
    assert!(matches!(r2.unwrap(), OopzRestore::Ready { .. }));
    assert_eq!(max_active.load(Ordering::SeqCst), 1);
    assert_eq!(seen_sigs.lock().unwrap().as_slice(), ["sig-0", "sig-1"]);
}

#[tokio::test]
async fn kook_logout_preserves_active_oopz_voice_slot() {
    let _g = crate::audio::denoise::TEST_LOCK.lock().await;
    let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
    let session = crate::voice::VoiceSession::spawn(
        crate::platform::Platform::Oopz,
        "voice-1".into(),
        1,
        std::sync::Arc::new(|_| {}),
        crate::voice::MicPrefs::default(),
        |_ctl, _sink, _prefs| async move {
            let _ = done_rx.await;
        },
    );
    let mut slot = VoiceSlot::default();
    slot.talk.set(true);
    slot.volumes.insert("peer-1".into(), 50);
    slot.session = Some(session);

    let mut state = AppState {
        token: Some("kook-tok".into()),
        oopz: Some(OopzSession {
            cred: OopzCredential {
                uid: "u1".into(),
                signature: "sig".into(),
                device_id: "dev".into(),
                ..Default::default()
            },
        }),
        ..AppState::default()
    };
    reset(&mut state);
    let all_logged_out = state.oopz.is_none();
    assert!(!all_logged_out);

    let taken =
        take_platform_voice_on_logout(&mut slot, crate::platform::Platform::Kook, all_logged_out);
    assert!(taken.is_none());
    assert!(slot.session.is_some());
    assert_eq!(
        slot.current_platform(),
        Some(crate::platform::Platform::Oopz)
    );
    assert!(slot.talk.open());
    assert_eq!(slot.volumes.get("peer-1").copied(), Some(50));

    let taken_oopz =
        take_platform_voice_on_logout(&mut slot, crate::platform::Platform::Oopz, true);
    assert!(taken_oopz.is_some());
    assert!(slot.session.is_none());
    assert!(slot.volumes.is_empty());
    let _ = done_tx.send(());
    taken_oopz.unwrap().leave().await;
}
