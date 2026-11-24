use std::collections::{HashMap, HashSet, VecDeque};

use bytes::Bytes;

use super::denoise::Denoise;
use super::dsp::RATE;
use super::jitter::{Jitter, Stats};

mod decode;
#[cfg(test)]
mod tests;
mod throttle;
mod track;

pub use self::decode::{Decode, opus_decoder};
pub use self::throttle::Throttle;
pub use super::dsp::soft_limit as limit;

use self::decode::make_opus;
use self::track::{Track, TrackSource, push_bounded, push_bounded_i16};

pub const MAX_VOLUME: u16 = 200;
pub const MAX_PCM_BUFFER: usize = RATE as usize / 5;
const SPEAK_RMS: f32 = 0.005;
const SPEAK_HOLD: u64 = 48 * 300;
const MAX_FRAME: usize = 5760;

#[must_use]
pub fn gain(percent: u16) -> f32 {
    f32::from(percent.min(MAX_VOLUME)) / 100.0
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
