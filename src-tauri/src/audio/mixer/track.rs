use std::collections::VecDeque;

use super::super::denoise::Stage;
use super::super::jitter::{Jitter, Pull, Stats};
use super::{Decode, MAX_PCM_BUFFER};

const PCM_DENOISE_MIN: usize = 480;

pub(super) enum TrackSource {
    Rtp {
        jitter: Jitter,
        decoder: Box<dyn Decode>,
        frame: usize,
    },
    Pcm {
        queue: VecDeque<f32>,
    },
}

pub(super) fn push_bounded(queue: &mut VecDeque<f32>, samples: &[f32]) {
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

pub(super) fn push_bounded_i16(queue: &mut VecDeque<f32>, samples: &[i16]) {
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

pub(super) struct Track {
    pub(super) peer: String,
    pub(super) source: TrackSource,
    pub(super) pcm: VecDeque<f32>,
    pub(super) spoke: Option<u64>,
    pub(super) denoise: Option<Stage>,
    pub(super) buf: Vec<f32>,
}

impl Track {
    pub(super) fn retire(&self, retired: &mut Stats) {
        if let TrackSource::Rtp { jitter, .. } = &self.source {
            retired.add(&jitter.stats);
        }
    }

    pub(super) fn clear(&mut self) {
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

    pub(super) fn fill(&mut self, n: usize, scratch: &mut [f32]) -> bool {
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
