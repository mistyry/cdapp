use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use tokio::sync::mpsc;

use super::ctl::{EXIT_ROOM_TIMEOUT, drain_offline_ctl, exit_room_timeout, should_exit_room};
use super::health::{check_voice_health, on_agora_connection_state, on_wake};
use super::mic::{DEVICE_RETRY, MicHooks, drive_mic_actions, mic_retry_due};
use super::pcm::normalize_downlink_pcm;
use super::protocol::{encode_data_stream_msg, parse_data_stream_msg};
use crate::audio::mic::{MicCtl, MicStatus};
use crate::voice::health::{Health, Problem};
use crate::voice::{Ctl, EndReason, Lost, MicPrefs, Outcome, Sink, VoiceEvent, health};

pub(super) fn test_sink() -> (Sink, Arc<Mutex<Vec<VoiceEvent>>>) {
    let log = Arc::new(Mutex::new(Vec::new()));
    let l = log.clone();
    (Arc::new(move |ev| l.lock().unwrap().push(ev)), log)
}

#[test]
fn encodes_and_decodes_oopz_data_stream() {
    let payload = encode_data_stream_msg("u-1", 871_355_211, true, false);
    let parsed = parse_data_stream_msg(&payload).unwrap();
    assert_eq!(parsed.uid, "u-1");
    assert_eq!(parsed.cid, Some(871_355_211));
    assert_eq!(parsed.m, Some(1));
    assert_eq!(parsed.hm, Some(0));
}

#[test]
fn rejects_invalid_data_stream_json() {
    assert!(parse_data_stream_msg(b"not-json").is_none());
    assert!(parse_data_stream_msg(br#"{"m":1}"#).is_none());
}

#[test]
fn downlink_pcm_resamples_non_48k_rates_and_mixes_channels() {
    let passthrough = normalize_downlink_pcm(&[100, -200, 300], 48_000, 1);
    assert!(matches!(passthrough, std::borrow::Cow::Borrowed(_)));
    assert_eq!(passthrough.as_ref(), &[100, -200, 300]);

    let ramp_16k: Vec<i16> = (0..160).map(|i| i * 100).collect();
    let up = normalize_downlink_pcm(&ramp_16k, 16_000, 1);
    assert_eq!(up.len(), 480);
    assert_eq!(up[0], 0);
    assert_eq!(up[3], 100);
    assert_eq!(up[6], 200);
    assert!(up.windows(2).all(|w| w[1] >= w[0]));

    let stereo_24k: Vec<i16> = (0..240).flat_map(|i| [i * 10, i * 30]).collect();
    let out = normalize_downlink_pcm(&stereo_24k, 24_000, 2);
    assert_eq!(out.len(), 480);
    assert_eq!(out[0], 0);
    assert_eq!(out[2], 20);
    assert_eq!(out[4], 40);

    let down_96k: Vec<i16> = (0..960).map(|i| i16::try_from(i * 10).unwrap()).collect();
    let down = normalize_downlink_pcm(&down_96k, 96_000, 1);
    assert_eq!(down.len(), 480);
    assert_eq!(down[0], 0);
    assert_eq!(down[1], 20);
}

#[derive(Default)]
struct MockMicHooks {
    capturing: bool,
    starts: usize,
    stops: usize,
    mute_calls: Vec<bool>,
    fail_unmute: bool,
    reports: Vec<(MicStatus, bool, Option<String>)>,
}

impl MicHooks for MockMicHooks {
    fn start_capture(&mut self) {
        self.capturing = true;
        self.starts += 1;
    }

    fn stop_capture(&mut self) -> impl std::future::Future<Output = ()> {
        if self.capturing {
            self.capturing = false;
            self.stops += 1;
        }
        std::future::ready(())
    }

    fn set_mic_mute(&mut self, muted: bool) -> Result<(), String> {
        self.mute_calls.push(muted);
        if !muted && self.fail_unmute {
            return Err("agora mute err".into());
        }
        Ok(())
    }

    fn report(&mut self, status: MicStatus, muted: bool, message: Option<String>) {
        self.reports.push((status, muted, message));
    }
}

#[tokio::test]
async fn unmuted_join_mute_then_unmute_restarts_capture() {
    let mut mic_ctl = MicCtl::new(false);
    let mut hooks = MockMicHooks::default();

    let (err, synced) = drive_mic_actions(
        mic_ctl.on_connected(true, false),
        &mut mic_ctl,
        false,
        &mut hooks,
    )
    .await;
    assert!(err.is_none());
    assert!(!synced);
    assert!(hooks.capturing);
    assert_eq!(hooks.starts, 1);
    assert!(mic_ctl.running());
    assert!(!mic_ctl.muted());

    let (err, synced) =
        drive_mic_actions(mic_ctl.set_muted(true), &mut mic_ctl, false, &mut hooks).await;
    assert!(err.is_none());
    assert!(synced);
    assert!(!hooks.capturing);
    assert_eq!(hooks.stops, 1);
    assert_eq!(hooks.mute_calls, vec![true]);
    assert!(!mic_ctl.running());
    assert!(mic_ctl.muted());

    let (err, synced) =
        drive_mic_actions(mic_ctl.set_muted(false), &mut mic_ctl, false, &mut hooks).await;
    assert!(err.is_none());
    assert!(synced);
    assert!(hooks.capturing);
    assert_eq!(hooks.starts, 2);
    assert_eq!(hooks.mute_calls, vec![true, false]);
    assert!(mic_ctl.running());
    assert!(!mic_ctl.muted());
}

#[tokio::test]
async fn muted_join_then_unmute_resumes_agora_and_starts_capture() {
    let mut mic_ctl = MicCtl::new(true);
    let mut hooks = MockMicHooks::default();

    let (err, synced) = drive_mic_actions(
        mic_ctl.on_connected(true, false),
        &mut mic_ctl,
        false,
        &mut hooks,
    )
    .await;
    assert!(err.is_none());
    assert!(synced);
    assert!(!hooks.capturing);
    assert_eq!(hooks.starts, 0);
    assert_eq!(hooks.mute_calls, vec![true]);
    assert!(!mic_ctl.running());
    assert!(mic_ctl.muted());

    let (err, synced) =
        drive_mic_actions(mic_ctl.set_muted(false), &mut mic_ctl, false, &mut hooks).await;
    assert!(err.is_none());
    assert!(synced);
    assert!(hooks.capturing);
    assert_eq!(hooks.starts, 1);
    assert_eq!(hooks.mute_calls, vec![true, false]);
    assert!(mic_ctl.running());
    assert!(!mic_ctl.muted());
}

#[tokio::test]
async fn unmute_error_reverts_mic_ctl_to_muted_without_starting_capture() {
    let mut mic_ctl = MicCtl::new(true);
    let mut hooks = MockMicHooks {
        fail_unmute: true,
        ..MockMicHooks::default()
    };

    let _ = drive_mic_actions(
        mic_ctl.on_connected(true, false),
        &mut mic_ctl,
        false,
        &mut hooks,
    )
    .await;
    hooks.reports.clear();

    let (err, synced) =
        drive_mic_actions(mic_ctl.set_muted(false), &mut mic_ctl, false, &mut hooks).await;
    assert_eq!(err.as_deref(), Some("agora mute err"));
    assert!(synced);
    assert!(!hooks.capturing);
    assert_eq!(hooks.starts, 0);
    assert!(mic_ctl.muted());
    assert!(!mic_ctl.running());
    assert_eq!(
        hooks.reports.last().map(|(s, m, _)| (*s, *m)),
        Some((MicStatus::Muted, true))
    );
}

#[tokio::test]
async fn device_retry_triggers_after_retry_window_unless_muted_or_server_disabled() {
    let mut mic_ctl = MicCtl::new(false);
    let mut hooks = MockMicHooks::default();
    let _ = drive_mic_actions(
        mic_ctl.on_connected(true, false),
        &mut mic_ctl,
        false,
        &mut hooks,
    )
    .await;
    let _ = drive_mic_actions(
        mic_ctl.on_failed(MicStatus::NoDevice, "none".into()),
        &mut mic_ctl,
        false,
        &mut hooks,
    )
    .await;
    assert!(!hooks.capturing);
    assert!(!mic_ctl.running());

    let t0 = Instant::now();
    let mut failed_at = Some(t0);
    assert!(
        mic_retry_due(
            &mut mic_ctl,
            &mut failed_at,
            false,
            t0 + Duration::from_secs(5)
        )
        .is_none()
    );
    assert!(failed_at.is_some());

    let acts = mic_retry_due(&mut mic_ctl, &mut failed_at, false, t0 + DEVICE_RETRY).unwrap();
    assert!(failed_at.is_none());
    let (err, synced) = drive_mic_actions(acts, &mut mic_ctl, false, &mut hooks).await;
    assert!(err.is_none());
    assert!(synced);
    assert!(hooks.capturing);
    assert!(mic_ctl.running());
}

#[test]
fn should_exit_room_matches_non_server_ended_outcomes() {
    assert!(should_exit_room(&Outcome::End(EndReason::Left, None)));
    assert!(should_exit_room(&Outcome::End(
        EndReason::JoinFailed,
        Some("err".into()),
    )));
    assert!(should_exit_room(&Outcome::End(
        EndReason::Lost,
        Some("lost".into()),
    )));
    assert!(should_exit_room(&Outcome::End(EndReason::Exited, None)));
    assert!(should_exit_room(&Outcome::Lost(Lost {
        message: "lost".into(),
        urgent: false,
        stable: false,
    })));
    assert!(!should_exit_room(&Outcome::End(
        EndReason::Kicked,
        Some("kicked".into()),
    )));
    assert!(!should_exit_room(&Outcome::End(EndReason::Replaced, None)));
    assert!(!should_exit_room(&Outcome::End(
        EndReason::Password,
        Some("pw".into()),
    )));
    assert!(!should_exit_room(&Outcome::End(
        EndReason::Unauthorized,
        Some("unauth".into()),
    )));
}

#[tokio::test]
async fn exit_room_timeout_completes_fast_and_bounds_slow_requests() {
    assert!(EXIT_ROOM_TIMEOUT < crate::voice::LEAVE_TIMEOUT);
    assert!(exit_room_timeout(std::future::ready(Ok::<(), &str>(()))).await);
    assert!(!exit_room_timeout(std::future::ready(Err::<(), &str>("boom"))).await);

    let t0 = Instant::now();
    let ok = exit_room_timeout(async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        Ok::<(), &str>(())
    })
    .await;
    let took = t0.elapsed();
    assert!(!ok);
    assert!(
        took >= EXIT_ROOM_TIMEOUT.saturating_sub(Duration::from_millis(50)),
        "{took:?}"
    );
    assert!(took < crate::voice::LEAVE_TIMEOUT, "{took:?}");
}

#[test]
fn drain_offline_ctl_drains_toggles_and_detects_leave_or_disconnect() {
    use tokio::sync::oneshot;

    let (sink, events) = test_sink();
    let prefs = Arc::new(Mutex::new(MicPrefs::default()));
    let (ctl_tx, mut ctl_rx) = mpsc::unbounded_channel();

    let (mute_tx, mut mute_rx) = oneshot::channel();
    let (deaf_tx, mut deaf_rx) = oneshot::channel();
    ctl_tx.send(Ctl::Mute(true, mute_tx)).unwrap();
    ctl_tx.send(Ctl::Deafen(true, deaf_tx)).unwrap();
    assert!(drain_offline_ctl(&mut ctl_rx, &sink, &prefs));
    assert!(mute_rx.try_recv().unwrap().is_ok());
    assert!(deaf_rx.try_recv().unwrap().is_ok());
    let p = crate::voice::prefs_get(&prefs);
    assert!(p.muted);
    assert!(p.deafen.on());
    assert!(!events.lock().unwrap().is_empty());

    let (unmute_tx, mut unmute_rx) = oneshot::channel();
    ctl_tx.send(Ctl::Mute(false, unmute_tx)).unwrap();
    ctl_tx.send(Ctl::Leave).unwrap();
    assert!(!drain_offline_ctl(&mut ctl_rx, &sink, &prefs));
    assert!(unmute_rx.try_recv().unwrap().is_ok());

    drop(ctl_tx);
    assert!(!drain_offline_ctl(&mut ctl_rx, &sink, &prefs));
}

#[test]
fn connected_health_handles_disconnect_grace_recovery_and_failed() {
    let t0 = Instant::now();
    let w0 = SystemTime::now();
    let s = Duration::from_secs(1);
    let mut health = Health::default();
    assert!(check_voice_health(&mut health, t0, t0, w0).is_none());

    assert!(on_agora_connection_state(&mut health, 1, 0, t0, t0 + s).is_none());
    assert!(health.disconnected());
    assert!(check_voice_health(&mut health, t0, t0 + 3 * s, w0 + 3 * s).is_none());

    assert!(on_agora_connection_state(&mut health, 3, 0, t0, t0 + 4 * s).is_none());
    assert!(!health.disconnected());
    assert!(check_voice_health(&mut health, t0, t0 + 10 * s, w0 + 10 * s).is_none());

    assert!(on_agora_connection_state(&mut health, 4, 2, t0, t0 + 11 * s).is_none());
    assert!(health.disconnected());
    assert!(check_voice_health(&mut health, t0, t0 + 15 * s, w0 + 15 * s).is_none());

    let lost = check_voice_health(&mut health, t0, t0 + 16 * s, w0 + 16 * s).unwrap();
    assert_eq!(lost.message, Problem::Disconnected.message());
    assert!(!lost.urgent);
    assert!(!lost.stable);

    let failed =
        on_agora_connection_state(&mut health, 5, 9, t0, t0 + health::STABLE_AFTER).unwrap();
    assert_eq!(failed.message, "Agora 连接失败：9");
    assert!(!failed.urgent);
    assert!(failed.stable);
}

#[test]
fn connected_health_handles_sleep_skew_and_wake() {
    let t0 = Instant::now();
    let w0 = SystemTime::now();
    let s = Duration::from_secs(1);

    let mut healthy = Health::default();
    assert!(check_voice_health(&mut healthy, t0, t0, w0).is_none());
    assert!(on_wake(&mut healthy, t0, t0 + 2 * s, w0 + 2 * s).is_none());

    assert!(on_agora_connection_state(&mut healthy, 4, 1, t0, t0 + 3 * s).is_none());
    let wake_down = on_wake(&mut healthy, t0, t0 + 4 * s, w0 + 4 * s).unwrap();
    assert!(wake_down.urgent);
    assert!(!wake_down.stable);
    assert_eq!(wake_down.message, "网络恢复后重新连接");

    let mut slept = Health::default();
    assert!(check_voice_health(&mut slept, t0, t0, w0).is_none());
    let tick_slept = check_voice_health(&mut slept, t0, t0 + 2 * s, w0 + 62 * s).unwrap();
    assert_eq!(tick_slept.message, Problem::Slept.message());
    assert!(tick_slept.urgent);
    assert!(!tick_slept.stable);

    let mut wake_slept_health = Health::default();
    assert!(check_voice_health(&mut wake_slept_health, t0, t0, w0).is_none());
    let wake_slept = on_wake(
        &mut wake_slept_health,
        t0,
        t0 + health::STABLE_AFTER + 2 * s,
        w0 + health::STABLE_AFTER + 62 * s,
    )
    .unwrap();
    assert_eq!(wake_slept.message, Problem::Slept.message());
    assert!(wake_slept.urgent);
    assert!(wake_slept.stable);
}
