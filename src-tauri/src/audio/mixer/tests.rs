use std::time::{Duration, Instant};

use super::*;

struct Fake;
impl Decode for Fake {
    fn decode(&mut self, p: &[u8], out: &mut [f32], fec: bool) -> usize {
        let n = if fec { out.len() } else { 960 };
        out[..n].fill(f32::from(p[0]) / 100.0);
        n
    }
    fn conceal(&mut self, out: &mut [f32]) -> usize {
        out.fill(0.0);
        out.len()
    }
}

fn mixer() -> Mixer {
    Mixer::with_decoder(|| Some(Box::new(Fake)))
}

fn feed(m: &mut Mixer, ssrc: u32, amp: u8, from: u16, count: u16) {
    for s in from..from + count {
        m.push(ssrc, s, u32::from(s) * 960, Bytes::from(vec![amp]));
    }
}

fn render(m: &mut Mixer, n: usize) -> Vec<f32> {
    let mut out = vec![0.0; n];
    m.render(&mut out);
    out
}

#[test]
fn limiter_is_bounded_and_transparent_below_knee() {
    assert!((limit(0.5) - 0.5).abs() < f32::EPSILON);
    assert!((limit(-0.8) + 0.8).abs() < f32::EPSILON);
    for x in [1.0, 2.0, 10.0, -50.0] {
        assert!(limit(x).abs() <= 1.0, "{x}");
    }
    assert!(limit(1.5) > limit(1.0), "限幅单调");
}

#[test]
fn three_tracks_are_all_mixed_with_volumes() {
    let mut m = mixer();
    m.add_track(1, "a");
    m.add_track(2, "b");
    m.add_track(3, "c");
    feed(&mut m, 1, 10, 0, 5);
    feed(&mut m, 2, 20, 0, 5);
    feed(&mut m, 3, 30, 0, 5);
    let out = render(&mut m, 960);
    assert!((out[0] - 0.6).abs() < 1e-5, "{}", out[0]);
    assert_eq!(m.speaking(), vec!["a", "b", "c"]);
    m.set_volume("a", 0);
    m.set_volume("c", 250);
    m.set_master(50);
    let out = render(&mut m, 960);
    assert!((out[0] - 0.4).abs() < 1e-5, "{}", out[0]);
    m.set_master(200);
    let out = render(&mut m, 960);
    assert!(out[0] <= 1.0 && out[0] > 0.8);
}

#[test]
fn removed_or_paused_tracks_leave_no_sound() {
    let mut m = mixer();
    m.add_track(1, "a");
    m.add_track(2, "b");
    feed(&mut m, 1, 50, 0, 10);
    feed(&mut m, 2, 50, 0, 10);
    assert!(render(&mut m, 960)[0] > 0.9);
    m.remove_track(2);
    m.clear_track(1);
    assert!(render(&mut m, 4800).iter().all(|&x| x == 0.0));
    m.remove_peer("a");
    assert_eq!(m.track_count(), 0);
    feed(&mut m, 1, 50, 20, 10);
    assert!(render(&mut m, 960).iter().all(|&x| x == 0.0));
}

#[test]
fn underrun_outputs_silence_without_repeating() {
    let mut m = mixer();
    m.add_track(1, "a");
    feed(&mut m, 1, 40, 0, 4);
    let out = render(&mut m, 960 * 6);
    let loud = out.iter().filter(|&&x| x != 0.0).count();
    assert_eq!(loud, 960 * 4, "只播放已到达的包，不重复");
    render(&mut m, 48 * 400);
    assert_eq!(m.speaking(), Vec::<String>::new());
    let (s, depth) = m.stats();
    assert_eq!((s.packets, s.underruns, depth), (4, 1, 0));
    m.remove_peer("a");
    assert_eq!(m.stats().0.packets, 4);
}

#[test]
fn lost_packet_is_concealed_in_place() {
    let mut m = mixer();
    m.add_track(1, "a");
    for s in [0u16, 1, 2, 4, 5] {
        m.push(1, s, u32::from(s) * 960, Bytes::from(vec![10]));
    }
    let out = render(&mut m, 960 * 6);
    assert!(out.iter().all(|&x| (x - 0.1).abs() < 1e-5));
}

#[test]
fn throttle_limits_speaking_reports() {
    let t0 = Instant::now();
    let mut t = Throttle::new(Duration::from_millis(200));
    assert_eq!(t.update(t0, vec!["a".into()]), Some(vec!["a".into()]));
    assert_eq!(t.update(t0, vec!["a".into()]), None, "列表未变化");
    let t1 = t0 + Duration::from_millis(50);
    assert_eq!(t.update(t1, vec![]), None, "间隔内不上报");
    let t2 = t0 + Duration::from_millis(210);
    assert_eq!(t.update(t2, vec![]), Some(vec![]), "间隔后上报");
    assert_eq!(t.update(t2, vec![]), None);
}

#[test]
fn peer_denoise_applies_to_existing_and_new_tracks() {
    let mut m = mixer();
    m.add_track(1, "a");
    m.set_peer_denoise("a", true);
    assert!(m.tracks[&1].denoise.is_some());
    m.add_track(2, "a");
    m.add_track(3, "b");
    assert!(m.tracks[&2].denoise.is_some());
    assert!(m.tracks[&3].denoise.is_none());
    assert_eq!(m.denoisers().len(), 1);
    m.set_denoised(&HashSet::from(["b".to_owned()]));
    assert!(m.tracks[&1].denoise.is_none());
    assert!(m.tracks[&3].denoise.is_some());
}

#[test]
fn denoised_track_still_renders() {
    let mut m = mixer();
    m.denoise_base
        .set_mode(super::super::denoise::Mode::Rnnoise);
    m.add_track(1, "a");
    m.set_peer_denoise("a", true);
    feed(&mut m, 1, 50, 0, 20);
    let mut total = 0;
    for _ in 0..30 {
        total += render(&mut m, 480).len();
    }
    assert_eq!(total, 30 * 480);
}

#[test]
fn pcm_tracks_mix_with_volumes_master_limiter_and_speaking() {
    let mut m = Mixer::with_decoder(|| None);
    m.add_pcm_track(10, "a");
    m.add_pcm_track(20, "b");
    m.push_pcm(10, &[0.1; 480]);
    m.push_pcm(20, &[0.2; 480]);
    let out = render(&mut m, 480);
    assert!((out[0] - 0.3).abs() < 1e-5, "{}", out[0]);
    assert_eq!(m.speaking(), vec!["a", "b"]);

    m.set_volume("a", 0);
    m.set_volume("b", 200);
    m.set_master(50);
    m.push_pcm(10, &[0.5; 480]);
    m.push_pcm(20, &[0.2; 480]);
    let out = render(&mut m, 480);
    assert!((out[0] - 0.2).abs() < 1e-5, "{}", out[0]);

    m.set_master(200);
    m.push_pcm(20, &[0.6; 480]);
    let out = render(&mut m, 480);
    assert!(out[0] <= 1.0 && out[0] > 0.8, "{}", out[0]);

    render(&mut m, 48 * 400);
    assert_eq!(m.speaking(), Vec::<String>::new());
}

#[test]
fn pcm_i16_converts_and_ignores_wrong_track_kind() {
    let mut m = mixer();
    m.add_track(1, "rtp");
    m.add_pcm_track(2, "pcm");
    m.push_pcm_i16(1, &[16384; 480]);
    m.push(2, 0, 0, Bytes::from_static(&[10]));
    m.push_pcm_i16(2, &[16384, -16384, -32768, 0, 8192]);
    let out = render(&mut m, 5);
    assert!((out[0] - 0.5).abs() < 1e-5);
    assert!((out[1] + 0.5).abs() < 1e-5);
    assert!((out[2] - limit(-1.0)).abs() < 1e-5);
    assert!(out[3].abs() < 1e-6);
    assert!((out[4] - 0.25).abs() < 1e-5);
}

#[test]
fn pcm_track_supports_peer_denoise() {
    let mut m = Mixer::with_decoder(|| None);
    m.denoise_base
        .set_mode(super::super::denoise::Mode::Rnnoise);
    m.add_pcm_track(1, "a");
    m.set_peer_denoise("a", true);
    assert!(m.tracks[&1].denoise.is_some());
    #[allow(clippy::cast_precision_loss)]
    let tone: Vec<f32> = (0..960)
        .map(|i| 0.3 * (i as f32 * 2.0 * std::f32::consts::PI * 440.0 / 48_000.0).sin())
        .collect();
    m.push_pcm(1, &tone);
    let first = render(&mut m, 480);
    let second = render(&mut m, 480);
    assert_eq!(first.len() + second.len(), 960);
    assert!(first.iter().chain(second.iter()).any(|&s| s.abs() > 1e-4));
}

#[test]
fn pcm_track_buffer_is_bounded_and_keeps_newest() {
    let mut m = Mixer::with_decoder(|| None);
    m.add_pcm_track(1, "a");
    m.push_pcm(1, &vec![0.1; MAX_PCM_BUFFER]);
    m.push_pcm(1, &vec![0.4; 500]);
    let (_, depth_ms) = m.stats();
    assert_eq!(depth_ms, u32::try_from(MAX_PCM_BUFFER / 48).unwrap());
    let first = render(&mut m, MAX_PCM_BUFFER - 500);
    let tail = render(&mut m, 500);
    assert!(first.iter().all(|&x| (x - 0.1).abs() < 1e-5));
    assert!(tail.iter().all(|&x| (x - 0.4).abs() < 1e-5));
    assert!(render(&mut m, 64).iter().all(|&x| x == 0.0));

    let big = vec![16384i16; MAX_PCM_BUFFER + 1024];
    m.push_pcm_i16(1, &big);
    let drained = render(&mut m, MAX_PCM_BUFFER + 100);
    let non_zero = drained.iter().filter(|&&x| x != 0.0).count();
    assert_eq!(non_zero, MAX_PCM_BUFFER);
}

#[test]
fn pcm_tracks_clear_and_remove_cleanly() {
    let mut m = Mixer::with_decoder(|| None);
    m.add_pcm_track(1, "a");
    m.add_pcm_track(2, "a");
    m.add_pcm_track(3, "b");
    m.push_pcm(1, &[0.2; 480]);
    m.push_pcm(2, &[0.2; 480]);
    m.push_pcm(3, &[0.3; 480]);

    m.clear_track(1);
    let out = render(&mut m, 480);
    assert!((out[0] - 0.5).abs() < 1e-5, "{}", out[0]);

    m.push_pcm(2, &[0.2; 480]);
    m.push_pcm(3, &[0.3; 480]);
    m.clear_all();
    assert!(render(&mut m, 480).iter().all(|&x| x == 0.0));
    assert_eq!(m.speaking(), Vec::<String>::new());

    m.remove_track(1);
    assert_eq!(m.track_count(), 2);
    m.remove_peer("a");
    assert_eq!(m.track_count(), 1);
    m.reset();
    assert_eq!(m.track_count(), 0);
}

#[test]
fn ensure_pcm_track_is_idempotent_and_preserves_buffered_samples() {
    let mut m = mixer();
    m.set_peer_denoise("u-real", true);
    m.ensure_pcm_track(77, "u-real");
    m.push_pcm_i16(77, &[16384; 240]);
    m.ensure_pcm_track(77, "u-real");
    m.push_pcm_i16(77, &[16384; 240]);
    assert_eq!(m.track_count(), 1);
    assert_eq!(m.stats().1, 10);

    m.ensure_pcm_track(88, "88");
    m.push_pcm_i16(88, &[8192; 480]);
    m.ensure_pcm_track(88, "u-real");
    assert!(m.tracks[&88].denoise.is_some());
    assert_eq!(m.tracks[&88].peer, "u-real");
    assert_eq!(m.stats().1, 10);

    let out = render(&mut m, 480);
    assert!(out.iter().all(|&s| s.abs() > 0.0));
    assert_eq!(m.speaking(), vec!["u-real"]);

    m.add_track(99, "rtp-peer");
    m.push(99, 0, 0, Bytes::from_static(&[10]));
    m.ensure_pcm_track(99, "pcm-peer");
    m.push_pcm_i16(99, &[16384; 480]);
    let out = render(&mut m, 480);
    assert!((out[0] - 0.5).abs() < 1e-5);
}
