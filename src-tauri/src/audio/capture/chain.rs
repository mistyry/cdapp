use std::sync::{Arc, Mutex};

use tokio::sync::Notify;

use super::super::denoise::{Denoise, Stage};
use super::super::dsp::{Bounded, Framer, Gain, RATE, Resampler, ZeroProbe, mixdown};
use super::{QUEUE_FRAMES, ZERO_WINDOW};

#[derive(Clone)]
pub(super) struct Frames {
    pub(super) queue: Arc<Mutex<Bounded<Vec<i16>>>>,
    pub(super) ready: Arc<Notify>,
}

impl Frames {
    pub(super) fn new() -> Self {
        Self {
            queue: Arc::new(Mutex::new(Bounded::new(QUEUE_FRAMES))),
            ready: Arc::new(Notify::new()),
        }
    }

    pub(super) fn push(&self, frames: Vec<Vec<i16>>) {
        if frames.is_empty() {
            return;
        }
        if let Ok(mut q) = self.queue.lock() {
            for f in frames {
                q.push(f);
            }
        }
        self.ready.notify_one();
    }

    pub(super) fn pop(&self, reported: &mut u64) -> Option<(Vec<i16>, u64)> {
        let mut q = self.queue.lock().ok()?;
        let f = q.pop()?;
        let dropped = q.dropped() - *reported;
        *reported = q.dropped();
        Some((f, dropped))
    }

    pub(super) fn dropped(&self) -> u64 {
        self.queue.lock().map_or(0, |q| q.dropped())
    }
}

pub(super) struct Chain {
    channels: usize,
    gain: Gain,
    resampler: Resampler,
    denoise: Stage,
    framer: Framer,
    probe: ZeroProbe,
    reported: bool,
}

impl Chain {
    pub(super) fn new(rate: u32, channels: usize, gain: Gain, denoise: &Denoise) -> Self {
        Self {
            channels,
            gain,
            resampler: Resampler::new(rate, RATE),
            denoise: denoise.stage(),
            framer: Framer::default(),
            probe: ZeroProbe::new(ZERO_WINDOW),
            reported: false,
        }
    }

    pub(super) fn feed(&mut self, data: &[f32], frames: &Frames) -> bool {
        let mut mono = mixdown(data, self.channels);
        let zero = self.probe.feed(&mono) == Some(true) && !self.reported;
        if zero {
            self.reported = true;
        }
        self.gain.apply(&mut mono);
        let mut out = self.resampler.process(&mono);
        self.denoise.process(&mut out);
        frames.push(self.framer.push(&out));
        zero
    }
}
