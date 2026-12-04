use std::time::Duration;

use super::super::bridge::{BridgeError, Frame, Vendor};
use super::frames::{GOP_LIMIT, Gate, Gop, pack};
use super::pacing::{
    AGORA_REJOIN_EVERY, KEY_CHECK_AFTER, KEY_FRAME_EVERY, OWN_KEY_FRAME_EVERY, RejoinOutcome, Why,
    check_key_later, classify_rejoin, key_interval, key_overdue, own_vendor, rearm, throttled,
};
use super::{FrameSink, Frames, Request, WatchState};
use crate::error::AppError;

#[test]
fn packs_frame_header() {
    let data = [0u8, 0, 0, 1, 0x67];
    let out = pack(&Frame {
        data: &data,
        codec: 1,
        key: true,
        width: 1920,
        height: 1080,
        ts_us: 0x0102_0304_0506_0708,
    });
    assert_eq!(out.len(), 14 + data.len());
    assert_eq!(&out[..2], &[1, 1]);
    assert_eq!(u16::from_le_bytes([out[2], out[3]]), 1920);
    assert_eq!(u16::from_le_bytes([out[4], out[5]]), 1080);
    assert_eq!(
        i64::from_le_bytes(out[6..14].try_into().unwrap()),
        0x0102_0304_0506_0708
    );
    assert_eq!(&out[14..], &data);
}

#[test]
fn own_request_is_same_user() {
    let mut r = Request {
        channel_id: "c".into(),
        user_id: "1".into(),
        liver: "1".into(),
        volume: 100,
    };
    assert!(r.own());
    r.liver = "2".into();
    assert!(!r.own());
}

#[test]
fn own_follows_live_vendor() {
    assert_eq!(own_vendor(Some(Vendor::Agora)).unwrap(), Vendor::Agora);
    assert_eq!(own_vendor(Some(Vendor::Volc)).unwrap(), Vendor::Volc);
    assert_eq!(own_vendor(None).unwrap_err().to_string(), "没有在屏幕共享");
}

#[test]
fn throttled_request_reports_when_due() {
    let now = tokio::time::Instant::now();
    let every = AGORA_REJOIN_EVERY;
    assert_eq!(throttled(None, now, every), None);
    assert_eq!(throttled(Some(now - every), now, every), None);
    let last = now - Duration::from_secs(3);
    assert_eq!(throttled(Some(last), now, every), Some(last + every));
}

#[test]
fn published_schedules_key_check() {
    let now = tokio::time::Instant::now();
    assert_eq!(check_key_later(None, now), Some(now + KEY_CHECK_AFTER));
    let earlier = now + Duration::from_millis(500);
    assert_eq!(check_key_later(Some(earlier), now), Some(earlier));
    assert!(KEY_CHECK_AFTER < AGORA_REJOIN_EVERY);
}

#[test]
fn key_overdue_only_while_playing_and_gated() {
    let g = Gate::new();
    g.pass(true);
    g.need_key();
    assert!(key_overdue(&g, false, false));
    assert!(!key_overdue(&g, true, false));
    assert!(!key_overdue(&g, false, true));
    g.pass(true);
    assert!(!key_overdue(&g, false, false));
}

#[test]
fn gate_reports_waiting_until_key() {
    let g = Gate::new();
    assert!(g.waiting());
    assert_eq!(g.pass(false), (false, false));
    assert!(g.waiting());
    assert!(g.pass(true).0);
    assert!(!g.waiting());
    g.need_key();
    assert!(g.waiting());
}

#[test]
fn key_frame_intervals() {
    let agora = (false, Vendor::Agora);
    let volc = (false, Vendor::Volc);
    let own_agora = (true, Vendor::Agora);
    assert_eq!(key_interval(agora, Why::Subscribed), None);
    assert_eq!(key_interval(agora, Why::Resumed), None);
    assert_eq!(key_interval(agora, Why::Dropped), Some(AGORA_REJOIN_EVERY));
    assert_eq!(key_interval(volc, Why::Decoder), Some(KEY_FRAME_EVERY));
    assert_eq!(key_interval(volc, Why::Resumed), Some(Duration::ZERO));
    assert_eq!(key_interval(volc, Why::Redirected), Some(Duration::ZERO));
    assert_eq!(key_interval(own_agora, Why::Decoder), Some(KEY_FRAME_EVERY));
    assert_eq!(
        key_interval(own_agora, Why::Subscribed),
        Some(Duration::ZERO)
    );
    assert_eq!(
        key_interval(own_agora, Why::Redirected),
        Some(Duration::ZERO)
    );
}

#[test]
fn own_volc_resizes_only_when_replay_cannot_help() {
    let own = (true, Vendor::Volc);
    for why in [Why::Decoder, Why::Dropped, Why::Incomplete] {
        assert_eq!(key_interval(own, why), Some(OWN_KEY_FRAME_EVERY), "{why:?}");
    }
    assert!(OWN_KEY_FRAME_EVERY >= Duration::from_secs(5));
    for why in [Why::Subscribed, Why::Redirected, Why::Resumed] {
        assert_eq!(key_interval(own, why), None, "{why:?}");
    }
}

#[test]
fn redirect_reports_incomplete_cache() {
    let frames = Frames::new(Box::new(|_| Ok(())));
    frames.cache(true);
    assert!(!frames.replace(Box::new(|_| Ok(()))));
    frames.send(msg(true, 4)).unwrap();
    assert!(frames.replace(Box::new(|_| Ok(()))));
    frames.send(msg(false, GOP_LIMIT)).unwrap();
    assert!(!frames.replace(Box::new(|_| Ok(()))));
    frames.send(msg(false, 4)).unwrap();
    assert!(!frames.replace(Box::new(|_| Ok(()))));
    frames.send(msg(true, 4)).unwrap();
    assert!(frames.replace(Box::new(|_| Ok(()))));
    assert!(!frames.replace(Box::new(|_| Err("closed".into()))));
}

#[test]
fn gop_marks_overflow_until_next_key() {
    let mut g = Gop::default();
    g.push(&msg(true, 60), 100);
    assert!(g.complete());
    g.push(&msg(false, 60), 100);
    assert!(g.broken);
    assert!(!g.complete());
    g.push(&msg(true, 10), 100);
    assert!(g.complete());
}

#[test]
fn replay_keeps_order_with_concurrent_frames() {
    use std::sync::{Arc, Mutex, mpsc};
    let frames = Frames::new(Box::new(|_| Ok(())));
    frames.cache(true);
    frames.send(vec![1, 0]).unwrap();
    for i in 1..=3u8 {
        frames.send(vec![0, i]).unwrap();
    }
    let got = Arc::new(Mutex::new(Vec::new()));
    let (entered_tx, entered) = mpsc::channel::<()>();
    let (go, go_rx) = mpsc::channel::<()>();
    let go_rx = Mutex::new(go_rx);
    let g = got.clone();
    let sink: FrameSink = Box::new(move |m| {
        if m[1] == 0 {
            let _ = entered_tx.send(());
            let _ = go_rx.lock().unwrap().recv();
        }
        g.lock().unwrap().push(m[1]);
        Ok(())
    });
    let f = frames.clone();
    let replay = std::thread::spawn(move || f.replace(sink));
    entered.recv().unwrap();
    for i in 4..=6u8 {
        frames.send(vec![0, i]).unwrap();
    }
    go.send(()).unwrap();
    assert!(replay.join().unwrap());
    frames.send(vec![0, 7]).unwrap();
    assert_eq!(*got.lock().unwrap(), (0..=7).collect::<Vec<u8>>());
}

#[test]
fn resume_rearms_first_frame_while_waiting() {
    let g = Gate::new();
    assert_eq!(g.pass(true), (true, false));
    g.want_frame(true);
    assert_eq!(g.pass(false), (true, true));
    rearm(&g, true, true);
    assert_eq!(g.pass(false), (true, false));
    rearm(&g, false, false);
    assert_eq!(g.pass(false), (true, false));
    rearm(&g, false, true);
    assert_eq!(g.pass(false), (true, true));
}

fn msg(key: bool, len: usize) -> Vec<u8> {
    let mut m = vec![0u8; len];
    m[0] = u8::from(key);
    m
}

#[test]
fn gop_starts_at_key_frame() {
    let mut g = Gop::default();
    g.push(&msg(false, 10), 100);
    assert_eq!(g.frames.len(), 0);
    g.push(&msg(true, 10), 100);
    g.push(&msg(false, 10), 100);
    assert_eq!(g.frames.len(), 2);
    g.push(&msg(true, 20), 100);
    assert_eq!(g.frames.len(), 1);
    assert_eq!(g.bytes, 20);
}

#[test]
fn gop_drops_when_over_limit() {
    let mut g = Gop::default();
    g.push(&msg(true, 60), 100);
    g.push(&msg(false, 30), 100);
    assert_eq!(g.bytes, 90);
    g.push(&msg(false, 30), 100);
    assert_eq!(g.frames.len(), 0);
    assert_eq!(g.bytes, 0);
    g.push(&msg(false, 10), 100);
    assert_eq!(g.frames.len(), 0);
    g.push(&msg(true, 200), 100);
    assert_eq!(g.frames.len(), 0);
}

#[test]
fn redirect_replays_cached_gop() {
    use std::sync::{Arc, Mutex};
    let frames = Frames::new(Box::new(|_| Ok(())));
    frames.cache(true);
    frames.send(msg(false, 4)).unwrap();
    frames.send(msg(true, 4)).unwrap();
    frames.send(msg(false, 4)).unwrap();
    let got = Arc::new(Mutex::new(Vec::new()));
    let g = got.clone();
    frames.replace(Box::new(move |m| {
        g.lock().unwrap().push(m[0]);
        Ok(())
    }));
    assert_eq!(*got.lock().unwrap(), vec![1, 0]);
    frames.send(msg(false, 4)).unwrap();
    assert_eq!(*got.lock().unwrap(), vec![1, 0, 0]);
}

#[test]
fn no_replay_without_cache() {
    use std::sync::{Arc, Mutex};
    let frames = Frames::new(Box::new(|_| Ok(())));
    frames.send(msg(true, 4)).unwrap();
    let got = Arc::new(Mutex::new(0));
    let g = got.clone();
    frames.replace(Box::new(move |_| {
        *g.lock().unwrap() += 1;
        Ok(())
    }));
    assert_eq!(*got.lock().unwrap(), 0);
}

#[test]
fn gate_waits_for_key_and_reports_first_frame() {
    let g = Gate::new();
    assert_eq!(g.pass(false), (false, false));
    assert_eq!(g.pass(true), (true, false));
    g.want_frame(true);
    assert_eq!(g.pass(false), (true, true));
    assert_eq!(g.pass(false), (true, false));
    g.need_key();
    g.want_frame(true);
    assert_eq!(g.pass(false), (false, false));
    assert_eq!(g.pass(true), (true, true));
}

#[test]
fn frames_keep_flowing_across_redirect() {
    use std::sync::{Arc, Mutex};
    let got = Arc::new(Mutex::new(Vec::new()));
    let g = got.clone();
    let frames = Frames::new(Box::new(move |m| {
        g.lock().unwrap().push(m[1]);
        Ok(())
    }));
    frames.send(vec![1, 1]).unwrap();
    frames.send(vec![0, 2]).unwrap();
    let g = got.clone();
    assert!(!frames.replace(Box::new(move |m| {
        g.lock().unwrap().push(m[1] + 10);
        Ok(())
    })));
    frames.send(vec![0, 3]).unwrap();
    assert_eq!(*got.lock().unwrap(), vec![1, 2, 13]);
    let g = Gate::new();
    assert_eq!(g.pass(true), (true, false));
    assert_eq!(g.pass(false), (true, false));
}

#[test]
fn paused_state_serializes() {
    let v = serde_json::to_value(WatchState::Paused { paused: true }).unwrap();
    assert_eq!(v["kind"], "paused");
    assert_eq!(v["paused"], true);
}

#[test]
fn states_use_camel_case() {
    let v = serde_json::to_value(WatchState::Ended { message: None }).unwrap();
    assert_eq!(v["kind"], "ended");
    let v = serde_json::to_value(WatchState::Stats {
        kbps: 1,
        width: 2,
        height: 3,
        stalls: 0,
    })
    .unwrap();
    assert_eq!(v["kind"], "stats");
    assert_eq!(v["kbps"], 1);
    let v = serde_json::to_value(WatchState::Viewers {
        viewers: vec![super::super::signaling::ViewerInfo {
            id: "u1".into(),
            name: None,
            avatar: None,
        }],
        limit: None,
    })
    .unwrap();
    assert_eq!(v["kind"], "viewers");
    assert_eq!(v["viewers"][0]["id"], "u1");
    assert!(v["limit"].is_null());
}

#[test]
fn classify_rejoin_matches_agora_watch_leave_outcomes() {
    let agora = (false, Vendor::Agora);
    assert_eq!(classify_rejoin(agora, &Ok(Ok(()))), RejoinOutcome::Started);
    assert_eq!(
        classify_rejoin(agora, &Ok(Err(BridgeError::Join(-2)))),
        RejoinOutcome::Failed
    );
    assert_eq!(
        classify_rejoin(agora, &Ok(Err(BridgeError::State))),
        RejoinOutcome::None
    );
    assert_eq!(
        classify_rejoin(agora, &Err(AppError::Cancelled)),
        RejoinOutcome::None
    );
    for other in [
        (false, Vendor::Volc),
        (true, Vendor::Agora),
        (true, Vendor::Volc),
    ] {
        assert_eq!(classify_rejoin(other, &Ok(Ok(()))), RejoinOutcome::None);
        assert_eq!(
            classify_rejoin(other, &Ok(Err(BridgeError::Join(-2)))),
            RejoinOutcome::None
        );
    }
}
