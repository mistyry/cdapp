use std::collections::{HashMap, HashSet, VecDeque};

use bytes::Bytes;

use super::denoise::{Denoise, Stage};
use super::dsp::RATE;
use super::jitter::{Jitter, Pull, Stats};

pub const MAX_VOLUME: u16 = 200;
pub const MAX_PCM_BUFFER: usize = RATE as usize / 5;
const SPEAK_RMS: f32 = 0.005;
const SPEAK_HOLD: u64 = 48 * 300;
const MAX_FRAME: usize = 5760;
const PCM_DENOISE_MIN: usize = 480;

pub use super::dsp::soft_limit as limit;

#[must_use]
pub fn gain(percent: u16) -> f32 {
    f32::from(percent.min(MAX_VOLUME)) / 100.0
}

pub trait Decode: Send {
    fn decode(&mut self, packet: &[u8], out: &mut [f32], fec: bool) -> usize;
    fn conceal(&mut self, out: &mut [f32]) -> usize;
}

struct Opus(opus::Decoder);

impl Decode for Opus {
    fn decode(&mut self, packet: &[u8], out: &mut [f32], fec: bool) -> usize {
        match self.0.decode_float(packet, out, fec) {
            Ok(n) => n,
            Err(e) => {
                log::debug!("Opus 解码失败：{e}");
                0
            }
        }
    }

    fn conceal(&mut self, out: &mut [f32]) -> usize {
        self.0.decode_float(&[], out, false).unwrap_or(0)
    }
}

/// # Errors
///
/// libopus 初始化失败时返回错误。
pub fn opus_decoder() -> Result<Box<dyn Decode>, opus::Error> {
    Ok(Box::new(Opus(opus::Decoder::new(
        RATE,
        opus::Channels::Mono,
    )?)))
}

enum TrackSource {
    Rtp {
        jitter: Jitter,
        decoder: Box<dyn Decode>,
        frame: usize,
    },
    Pcm {
        queue: VecDeque<f32>,
    },
}

fn push_bounded(queue: &mut VecDeque<f32>, samples: &[f32]) {
    if samples.len() >= MAX_PCM_BUFFER {
        queue.clear();
        queue.extend(&samples[samples.len() - MAX_PCM_BUFFER..]);
        return;
    }
    let keep = MAX_PCM_BUFFER - samples.len();
    if queue.len() > keep {
        queue.drain(..queue.len() - keep);
    }
    queue.extend(samples);
}

fn push_bounded_i16(queue: &mut VecDeque<f32>, samples: &[i16]) {
    if samples.len() >= MAX_PCM_BUFFER {
        queue.clear();
        queue.extend(
            samples[samples.len() - MAX_PCM_BUFFER..]
                .iter()
                .map(|&s| f32::from(s) / 32768.0),
        );
        return;
    }
    let keep = MAX_PCM_BUFFER - samples.len();
    if queue.len() > keep {
        queue.drain(..queue.len() - keep);
    }
    queue.extend(samples.iter().map(|&s| f32::from(s) / 32768.0));
}

struct Track {
    peer: String,
    source: TrackSource,
    pcm: VecDeque<f32>,
    spoke: Option<u64>,
    denoise: Option<Stage>,
    buf: Vec<f32>,
}

impl Track {
    fn retire(&self, retired: &mut Stats) {
        if let TrackSource::Rtp { jitter, .. } = &self.source {
            retired.add(&jitter.stats);
        }
    }

    fn clear(&mut self) {
        match &mut self.source {
            TrackSource::Rtp { jitter, .. } => jitter.clear(),
            TrackSource::Pcm { queue } => queue.clear(),
        }
        self.pcm.clear();
        self.spoke = None;
        if let Some(d) = self.denoise.as_mut() {
            d.clear();
        }
    }

    fn fill(&mut self, n: usize, scratch: &mut [f32]) -> bool {
        while self.pcm.len() < n {
            let got = match &mut self.source {
                TrackSource::Rtp {
                    jitter,
                    decoder,
                    frame,
                } => {
                    let got = match jitter.pull() {
                        Pull::Packet(p) => decoder.decode(&p, scratch, false),
                        Pull::Lost { next: Some(p) } => {
                            let len = (*frame).min(scratch.len());
                            decoder.decode(&p, &mut scratch[..len], true)
                        }
                        Pull::Lost { next: None } => {
                            let len = (*frame).min(scratch.len());
                            decoder.conceal(&mut scratch[..len])
                        }
                        Pull::Wait => return false,
                    };
                    if got == 0 {
                        continue;
                    }
                    *frame = got;
                    got
                }
                TrackSource::Pcm { queue } => {
                    if queue.is_empty() {
                        return false;
                    }
                    let need = n - self.pcm.len();
                    let want = if self.denoise.is_some() {
                        need.max(PCM_DENOISE_MIN)
                    } else {
                        need
                    };
                    let take = queue.len().min(want).min(scratch.len());
                    for (dst, s) in scratch[..take].iter_mut().zip(queue.drain(..take)) {
                        *dst = s;
                    }
                    take
                }
            };
            if let Some(d) = self.denoise.as_mut() {
                self.buf.clear();
                self.buf.extend_from_slice(&scratch[..got]);
                d.process(&mut self.buf);
                self.pcm.extend(self.buf.drain(..));
            } else {
                self.pcm.extend(&scratch[..got]);
            }
        }
        true
    }
}

pub struct Mixer {
    tracks: HashMap<u32, Track>,
    volumes: HashMap<String, u16>,
    denoised: HashMap<String, Denoise>,
    denoise_base: Denoise,
    master: u16,
    clock: u64,
    scratch: Vec<f32>,
    make: fn() -> Option<Box<dyn Decode>>,
    retired: Stats,
    #[cfg(any(test, feature = "test-media"))]
    pub tap: Option<std::sync::Arc<std::sync::Mutex<Vec<f32>>>>,
}

fn make_opus() -> Option<Box<dyn Decode>> {
    opus_decoder()
        .map_err(|e| log::warn!("Opus 解码器初始化失败：{e}"))
        .ok()
}

impl Default for Mixer {
    fn default() -> Self {
        Self::with_decoder(make_opus)
    }
}

impl Mixer {
    #[must_use]
    pub fn with_decoder(make: fn() -> Option<Box<dyn Decode>>) -> Self {
        Self {
            tracks: HashMap::new(),
            volumes: HashMap::new(),
            denoised: HashMap::new(),
            denoise_base: Denoise::default(),
            master: 100,
            clock: 0,
            scratch: vec![0.0; MAX_FRAME],
            make,
            retired: Stats::default(),
            #[cfg(any(test, feature = "test-media"))]
            tap: None,
        }
    }

    fn new_track(&self, peer: &str, source: TrackSource) -> Track {
        Track {
            peer: peer.to_owned(),
            source,
            pcm: VecDeque::new(),
            spoke: None,
            denoise: self.denoised.get(peer).map(Denoise::stage),
            buf: Vec::with_capacity(MAX_FRAME * 2),
        }
    }

    pub fn add_track(&mut self, ssrc: u32, peer: &str) {
        let Some(decoder) = (self.make)() else {
            return;
        };
        let track = self.new_track(
            peer,
            TrackSource::Rtp {
                jitter: Jitter::new(),
                decoder,
                frame: 960,
            },
        );
        if let Some(old) = self.tracks.insert(ssrc, track) {
            old.retire(&mut self.retired);
        }
    }

    pub fn add_pcm_track(&mut self, id: u32, peer: &str) {
        let track = self.new_track(
            peer,
            TrackSource::Pcm {
                queue: VecDeque::new(),
            },
        );
        if let Some(old) = self.tracks.insert(id, track) {
            old.retire(&mut self.retired);
        }
    }

    pub fn ensure_pcm_track(&mut self, id: u32, peer: &str) {
        if let Some(track) = self.tracks.get_mut(&id)
            && matches!(track.source, TrackSource::Pcm { .. })
        {
            if track.peer != peer {
                peer.clone_into(&mut track.peer);
                track.denoise = self.denoised.get(peer).map(Denoise::stage);
            }
            return;
        }
        self.add_pcm_track(id, peer);
    }

    pub fn set_denoise_base(&mut self, base: Denoise) {
        self.denoise_base = base;
        let peers: HashSet<String> = self.denoised.keys().cloned().collect();
        self.denoised.clear();
        self.set_denoised(&peers);
    }

    pub fn set_peer_denoise(&mut self, peer: &str, on: bool) {
        if on == self.denoised.contains_key(peer) {
            return;
        }
        if on {
            self.denoised
                .insert(peer.to_owned(), self.denoise_base.child());
        } else {
            self.denoised.remove(peer);
        }
        let d = self.denoised.get(peer);
        for t in self.tracks.values_mut().filter(|t| t.peer == peer) {
            t.denoise = d.map(Denoise::stage);
        }
    }

    pub fn set_denoised(&mut self, peers: &HashSet<String>) {
        let old: Vec<String> = self
            .denoised
            .keys()
            .filter(|p| !peers.contains(*p))
            .cloned()
            .collect();
        for p in old {
            self.set_peer_denoise(&p, false);
        }
        for p in peers {
            self.set_peer_denoise(p, true);
        }
    }

    #[must_use]
    pub fn denoisers(&self) -> Vec<Denoise> {
        self.denoised.values().cloned().collect()
    }

    pub fn remove_track(&mut self, ssrc: u32) {
        if let Some(t) = self.tracks.remove(&ssrc) {
            t.retire(&mut self.retired);
        }
    }

    pub fn remove_peer(&mut self, peer: &str) {
        let retired = &mut self.retired;
        self.tracks.retain(|_, t| {
            let keep = t.peer != peer;
            if !keep {
                t.retire(retired);
            }
            keep
        });
    }

    pub fn clear_track(&mut self, ssrc: u32) {
        if let Some(t) = self.tracks.get_mut(&ssrc) {
            t.clear();
        }
    }

    pub fn clear_all(&mut self) {
        for t in self.tracks.values_mut() {
            t.clear();
        }
    }

    pub fn reset(&mut self) {
        for t in self.tracks.values() {
            t.retire(&mut self.retired);
        }
        self.tracks.clear();
    }

    #[must_use]
    pub fn stats(&self) -> (Stats, u32) {
        let mut s = self.retired;
        let mut depth = 0;
        for t in self.tracks.values() {
            match &t.source {
                TrackSource::Rtp { jitter, .. } => {
                    s.add(&jitter.stats);
                    depth = depth.max(jitter.buffered() / 48);
                }
                TrackSource::Pcm { queue } => {
                    let buffered =
                        u32::try_from((queue.len() + t.pcm.len()) / 48).unwrap_or(u32::MAX);
                    depth = depth.max(buffered);
                }
            }
        }
        (s, depth)
    }

    #[must_use]
    pub fn track_count(&self) -> usize {
        self.tracks.len()
    }

    pub fn push(&mut self, ssrc: u32, seq: u16, timestamp: u32, payload: Bytes) {
        if let Some(Track {
            source: TrackSource::Rtp { jitter, .. },
            ..
        }) = self.tracks.get_mut(&ssrc)
        {
            jitter.push(seq, timestamp, payload);
        }
    }

    pub fn push_pcm(&mut self, id: u32, samples: &[f32]) {
        if let Some(Track {
            source: TrackSource::Pcm { queue },
            ..
        }) = self.tracks.get_mut(&id)
        {
            push_bounded(queue, samples);
        }
    }

    pub fn push_pcm_i16(&mut self, id: u32, samples: &[i16]) {
        if let Some(Track {
            source: TrackSource::Pcm { queue },
            ..
        }) = self.tracks.get_mut(&id)
        {
            push_bounded_i16(queue, samples);
        }
    }

    pub fn set_volume(&mut self, peer: &str, percent: u16) {
        let v = percent.min(MAX_VOLUME);
        if v == 100 {
            self.volumes.remove(peer);
        } else {
            self.volumes.insert(peer.to_owned(), v);
        }
    }

    pub fn set_volumes(&mut self, volumes: &HashMap<String, u16>) {
        self.volumes.clone_from(volumes);
        self.volumes.retain(|_, v| *v != 100);
    }

    pub fn set_master(&mut self, percent: u16) {
        self.master = percent.min(MAX_VOLUME);
    }

    #[allow(clippy::cast_precision_loss)]
    pub fn render(&mut self, out: &mut [f32]) {
        out.fill(0.0);
        let n = out.len();
        let master = gain(self.master);
        let clock = self.clock;
        for t in self.tracks.values_mut() {
            let full = t.fill(n, &mut self.scratch);
            let take = if full { n } else { t.pcm.len().min(n) };
            let g = master * self.volumes.get(&t.peer).copied().map_or(1.0, gain);
            let mut energy = 0.0f32;
            for (o, s) in out.iter_mut().zip(t.pcm.drain(..take)) {
                energy += s * s;
                *o += s * g;
            }
            if take > 0 && (energy / n as f32).sqrt() >= SPEAK_RMS {
                t.spoke = Some(clock + n as u64);
            }
        }
        for x in out.iter_mut() {
            *x = limit(*x);
        }
        self.clock += n as u64;
        #[cfg(any(test, feature = "test-media"))]
        if let Some(tap) = &self.tap
            && let Ok(mut v) = tap.lock()
        {
            v.extend_from_slice(out);
        }
    }

    #[must_use]
    pub fn speaking(&self) -> Vec<String> {
        let mut v: Vec<String> = self
            .tracks
            .values()
            .filter(|t| t.spoke.is_some_and(|s| self.clock <= s + SPEAK_HOLD))
            .map(|t| t.peer.clone())
            .collect();
        v.sort();
        v.dedup();
        v
    }
}

pub struct Throttle {
    interval: std::time::Duration,
    last: Option<std::time::Instant>,
    sent: Vec<String>,
}

impl Throttle {
    #[must_use]
    pub fn new(interval: std::time::Duration) -> Self {
        Self {
            interval,
            last: None,
            sent: Vec::new(),
        }
    }

    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.sent.is_empty()
    }

    pub fn update(&mut self, now: std::time::Instant, current: Vec<String>) -> Option<Vec<String>> {
        if current == self.sent {
            return None;
        }
        if self
            .last
            .is_some_and(|l| now.duration_since(l) < self.interval)
        {
            return None;
        }
        self.last = Some(now);
        self.sent.clone_from(&current);
        Some(current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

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
}
