use std::sync::Mutex;

use tokio::sync::Notify;

use super::super::dsp::{FRAME_SAMPLES, audio_level};
use super::chain::{Chain, Frames};
#[cfg(target_os = "macos")]
use super::device::Next;
use super::device::{Signal, classify, pick_device};
use super::pump::pump;
use super::*;

#[test]
fn talk_gate_is_shared_and_open_by_default() {
    let t = Talk::default();
    assert!(t.open());
    let c = t.clone();
    c.set(false);
    assert!(!t.open());
    t.set(true);
    assert!(c.open());
}

#[test]
fn missing_selected_device_falls_back_to_default() {
    let by_id = |id: &str| (id == "usb").then_some("usb");
    assert_eq!(
        pick_device(Some("usb"), by_id, || Some("默认设备")),
        Ok(("usb", false))
    );
    assert_eq!(
        pick_device(Some("gone"), by_id, || Some("默认设备")),
        Ok(("默认设备", true))
    );
    assert_eq!(
        pick_device(None, by_id, || Some("默认设备")),
        Ok(("默认设备", false))
    );
    assert!(matches!(
        pick_device(Some("gone"), by_id, || None::<&str>),
        Err((MicStatus::NoDevice, _))
    ));
}

#[test]
fn encoder_produces_60ms_frames() {
    let mut enc = encoder().unwrap();
    let mut out = vec![0u8; 4000];
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    let pcm: Vec<i16> = (0..FRAME_SAMPLES)
        .map(|i| ((i as f32 * 0.0576).sin() * 8000.0) as i16)
        .collect();
    let len = enc.encode(&pcm, &mut out).unwrap();
    assert!(len > 3 && len < 1000, "{len}");
    let mut dec = opus::Decoder::new(RATE, opus::Channels::Mono).unwrap();
    let mut back = vec![0i16; 5760];
    assert_eq!(
        dec.decode(&out[..len], &mut back, false).unwrap(),
        FRAME_SAMPLES
    );
}

#[test]
fn classify_silence_depends_on_platform() {
    let next = classify(Signal::Silent);
    #[cfg(target_os = "macos")]
    assert!(matches!(next, Some(Next::Fail(MicStatus::Denied, _))));
    #[cfg(not(target_os = "macos"))]
    assert!(next.is_none());
}

#[test]
fn chain_reports_silence_once_and_frames_resampled_input() {
    let frames = Frames::new();
    let mut chain = Chain::new(44_100, 2, Gain::default(), &Denoise::default());
    let mut zero = 0;
    for _ in 0..200 {
        if chain.feed(&[0.0; 1024], &frames) {
            zero += 1;
        }
    }
    assert_eq!(zero, 1);
    let q = frames.queue.lock().unwrap();
    assert_eq!(q.len(), QUEUE_FRAMES);
    assert!(q.dropped() >= 30, "{}", q.dropped());
}

#[test]
fn zero_gain_does_not_trigger_silence_detection() {
    let frames = Frames::new();
    let gain = Gain::default();
    gain.set(0);
    let mut chain = Chain::new(48_000, 1, gain.clone(), &Denoise::default());
    let mut hits = 0;
    for _ in 0..200 {
        if chain.feed(&[0.3; 1024], &frames) {
            hits += 1;
        }
    }
    assert_eq!(hits, 0);
    let q = frames.queue.lock().unwrap().pop().unwrap();
    assert!(q.iter().all(|&s| s == 0));
    gain.set(100);
    let f2 = Frames::new();
    chain.feed(&vec![0.3; FRAME_SAMPLES * 2], &f2);
    let mut last = None;
    while let Some(x) = f2.queue.lock().unwrap().pop() {
        last = Some(x);
    }
    assert!(last.unwrap().iter().any(|&s| s > 9000));
}

#[test]
fn frames_pop_reports_drops_once() {
    let f = Frames::new();
    f.push((0..7).map(|i| vec![i; 2]).collect());
    let mut reported = 0;
    assert_eq!(f.pop(&mut reported), Some((vec![2, 2], 2)));
    assert_eq!(f.pop(&mut reported), Some((vec![3, 3], 0)));
}

#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn tone_frame(amp: f32) -> Vec<i16> {
    (0..FRAME_SAMPLES)
        .map(|i| ((i as f32 * 0.0576).sin() * amp) as i16)
        .collect()
}

type OpusFrame = (Bytes, Duration, u8, u16);
type PcmFrame = (Vec<i16>, Duration, u8, u16);

#[derive(Default)]
struct MockOpus {
    frames: Mutex<Vec<OpusFrame>>,
    fail: AtomicBool,
    notify: Notify,
}

#[async_trait::async_trait]
impl OpusUplink for MockOpus {
    async fn write_opus(
        &self,
        frame: Bytes,
        duration: Duration,
        level: u8,
        skipped: u16,
    ) -> Result<(), String> {
        self.frames
            .lock()
            .unwrap()
            .push((frame, duration, level, skipped));
        self.notify.notify_waiters();
        if self.fail.load(Ordering::SeqCst) {
            return Err("send failed".into());
        }
        Ok(())
    }
}

#[derive(Default)]
struct MockPcm {
    frames: Mutex<Vec<PcmFrame>>,
    fail: AtomicBool,
    notify: Notify,
}

impl PcmUplink for MockPcm {
    fn write_pcm(
        &self,
        pcm: &[i16],
        duration: Duration,
        level: u8,
        skipped: u16,
    ) -> Result<(), String> {
        self.frames
            .lock()
            .unwrap()
            .push((pcm.to_vec(), duration, level, skipped));
        self.notify.notify_waiters();
        if self.fail.load(Ordering::SeqCst) {
            return Err("pcm send failed".into());
        }
        Ok(())
    }
}

#[tokio::test]
async fn opus_uplink_gates_encodes_meters_and_reports_failures() {
    let frames = Frames::new();
    let uplink = Arc::new(MockOpus::default());
    let talk = Talk::default();
    talk.set(false);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let handle = tokio::spawn(pump(
        frames.clone(),
        AudioUplink::Opus(uplink.clone()),
        talk.clone(),
        3,
        tx,
    ));

    let loud = tone_frame(8000.0);
    frames.push(vec![loud.clone()]);
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(uplink.frames.lock().unwrap().is_empty());
    assert!(rx.try_recv().is_err());

    talk.set(true);
    let want_level = audio_level(&loud);
    frames.push(vec![
        loud.clone(),
        loud.clone(),
        loud.clone(),
        loud.clone(),
        loud.clone(),
        loud.clone(),
    ]);
    let ev = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        ev,
        CaptureEvent::Level {
            epoch: 3,
            level: super::super::dsp::meter(want_level),
        }
    );

    let sent = uplink.frames.lock().unwrap().clone();
    assert!(sent.len() >= 4);
    assert_eq!(
        sent[0].1,
        Duration::from_millis(u64::from(super::super::dsp::FRAME_MS))
    );
    assert_eq!(sent[0].2, want_level);
    assert_eq!(sent[0].3, 1);
    let mut dec = opus::Decoder::new(RATE, opus::Channels::Mono).unwrap();
    let mut decoded = vec![0i16; 5760];
    assert_eq!(
        dec.decode(&sent[0].0, &mut decoded, false).unwrap(),
        FRAME_SAMPLES
    );

    uplink.fail.store(true, Ordering::SeqCst);
    let before = uplink.frames.lock().unwrap().len();
    frames.push(vec![loud.clone()]);
    tokio::time::timeout(Duration::from_secs(2), async {
        while uplink.frames.lock().unwrap().len() == before {
            uplink.notify.notified().await;
        }
    })
    .await
    .unwrap();

    frames.push(vec![vec![0i16; 10]]);
    let failed = tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            let ev = rx.recv().await.unwrap();
            if matches!(ev, CaptureEvent::Failed { .. }) {
                break ev;
            }
        }
    })
    .await
    .unwrap();
    assert!(matches!(
        failed,
        CaptureEvent::Failed {
            epoch: 3,
            status: MicStatus::Error,
            ..
        }
    ));
    let ok_count = handle.await.unwrap();
    assert_eq!(ok_count, 5);
}

#[tokio::test]
async fn pcm_uplink_gates_passes_raw_pcm_meters_and_tolerates_send_errors() {
    let frames = Frames::new();
    let uplink = Arc::new(MockPcm::default());
    let talk = Talk::default();
    talk.set(false);
    let (tx, mut rx) = mpsc::unbounded_channel();
    let handle = tokio::spawn(pump(
        frames.clone(),
        AudioUplink::Pcm(uplink.clone()),
        talk.clone(),
        9,
        tx,
    ));

    let sample = tone_frame(10_000.0);
    frames.push(vec![sample.clone()]);
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(uplink.frames.lock().unwrap().is_empty());

    talk.set(true);
    let want_level = audio_level(&sample);
    frames.push(vec![
        sample.clone(),
        sample.clone(),
        sample.clone(),
        sample.clone(),
        sample.clone(),
        sample.clone(),
        sample.clone(),
    ]);
    let ev = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        ev,
        CaptureEvent::Level {
            epoch: 9,
            level: super::super::dsp::meter(want_level),
        }
    );

    let sent = uplink.frames.lock().unwrap().clone();
    assert!(sent.len() >= 4);
    assert_eq!(sent[0].0, sample);
    assert_eq!(
        sent[0].1,
        Duration::from_millis(u64::from(super::super::dsp::FRAME_MS))
    );
    assert_eq!(sent[0].2, want_level);
    assert_eq!(sent[0].3, 2);

    uplink.fail.store(true, Ordering::SeqCst);
    let before = uplink.frames.lock().unwrap().len();
    frames.push(vec![
        sample.clone(),
        sample.clone(),
        sample.clone(),
        sample.clone(),
    ]);
    let ev = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        ev,
        CaptureEvent::Level {
            epoch: 9,
            level: super::super::dsp::meter(want_level),
        }
    );
    assert!(uplink.frames.lock().unwrap().len() >= before + 3);
    handle.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn capture_start_runs_pcm_uplink_with_tone_source() {
    let uplink = Arc::new(MockPcm::default());
    let (tx, mut rx) = mpsc::unbounded_channel();
    let cap = Capture::start(
        Source::Tone(440.0),
        Gain::default(),
        Denoise::default(),
        AudioUplink::Pcm(uplink.clone()),
        Talk::default(),
        4,
        tx,
    );
    let started = tokio::time::timeout(Duration::from_secs(2), rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(started, CaptureEvent::Started { epoch: 4, .. }));
    tokio::time::timeout(Duration::from_secs(2), async {
        while uplink.frames.lock().unwrap().is_empty() {
            uplink.notify.notified().await;
        }
    })
    .await
    .unwrap();
    let first = uplink.frames.lock().unwrap()[0].0.clone();
    assert_eq!(first.len(), FRAME_SAMPLES);
    cap.stop().await;
}
