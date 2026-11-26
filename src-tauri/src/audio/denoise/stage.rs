use std::sync::atomic::Ordering;

use super::{BLOCK, Denoise, Denoiser, Mode, broken, is_authorized};

pub(super) const RNN_FRAME: usize = nnnoiseless::FRAME_SIZE;
const MUTED_LOG: usize = 48_000 * 2;

pub struct Stage {
    shared: Denoise,
    pub(super) inst: Option<Denoiser>,
    pub(super) rnn: Option<Box<nnnoiseless::DenoiseState<'static>>>,
    pub(super) rnn_used: bool,
    active: Option<Mode>,
    pub(super) pending: Vec<f32>,
    pub(super) fallback: bool,
    muted: usize,
    muted_logged: bool,
}

impl Stage {
    pub(super) fn new(shared: Denoise) -> Self {
        Self {
            shared,
            inst: None,
            rnn: Some(nnnoiseless::DenoiseState::new()),
            rnn_used: false,
            active: None,
            pending: Vec::with_capacity(RNN_FRAME * 2),
            fallback: false,
            muted: 0,
            muted_logged: false,
        }
    }

    fn drop_inst(&mut self) {
        self.inst = None;
        self.muted = 0;
        self.muted_logged = false;
        self.shared.0.armed.store(false, Ordering::SeqCst);
    }

    fn flush(&mut self, samples: &mut Vec<f32>) {
        if !self.pending.is_empty() {
            let mut out = std::mem::take(&mut self.pending);
            out.append(samples);
            *samples = out;
        }
    }

    pub fn clear(&mut self) {
        self.pending.clear();
    }

    fn reset_rnn(&mut self) {
        if self.rnn_used {
            self.rnn = None;
            self.rnn_used = false;
        }
    }

    pub fn process(&mut self, samples: &mut Vec<f32>) {
        let want = self.shared.on().then(|| self.shared.mode());
        if want != self.active {
            self.flush(samples);
            if self.inst.is_some() {
                self.drop_inst();
            }
            self.reset_rnn();
            self.fallback = false;
            self.active = want;
        }
        match want {
            None => {}
            Some(Mode::Agora) => self.agora(samples),
            Some(Mode::Rnnoise) => self.rnnoise(samples),
        }
    }

    fn rnnoise(&mut self, samples: &mut Vec<f32>) {
        self.rnn_used = true;
        let rnn = self.rnn.get_or_insert_with(nnnoiseless::DenoiseState::new);
        self.pending.append(samples);
        let full = self.pending.len() / RNN_FRAME * RNN_FRAME;
        let mut out = [0.0f32; RNN_FRAME];
        let mut input = [0.0f32; RNN_FRAME];
        for frame in self.pending[..full].as_chunks_mut::<RNN_FRAME>().0 {
            for (i, s) in input.iter_mut().zip(frame.iter()) {
                *i = s * 32768.0;
            }
            rnn.process_frame(&mut out, &input);
            for (s, o) in frame.iter_mut().zip(out) {
                *s = o / 32768.0;
            }
        }
        samples.extend(self.pending.drain(..full));
    }

    fn set_fallback(&mut self, on: bool, samples: &mut Vec<f32>) {
        if self.fallback != on {
            self.flush(samples);
            self.reset_rnn();
            self.fallback = on;
        }
    }

    fn agora(&mut self, samples: &mut Vec<f32>) {
        if self.inst.is_some() && (broken() || !is_authorized()) {
            self.drop_inst();
        }
        if self.inst.is_none()
            && !broken()
            && is_authorized()
            && let Some(d) = self
                .shared
                .0
                .slot
                .try_lock()
                .ok()
                .and_then(|mut s| s.take())
        {
            self.inst = Some(d);
            self.shared.0.armed.store(true, Ordering::SeqCst);
        }
        if self.inst.is_none() {
            self.set_fallback(true, samples);
            return self.rnnoise(samples);
        }
        self.set_fallback(false, samples);
        let Some(inst) = self.inst.as_mut() else {
            return;
        };
        self.pending.append(samples);
        let full = self.pending.len() / BLOCK * BLOCK;
        let mut error = None;
        for block in self.pending[..full].as_chunks_mut::<BLOCK>().0 {
            let loud = block.iter().any(|s| s.abs() > 1e-3);
            if let Err(e) = inst.process(block) {
                error = Some(e);
                break;
            }
            if loud && block.iter().all(|s| *s == 0.0) {
                self.muted += BLOCK;
            } else if loud {
                if self.muted_logged {
                    log::info!("Agora 降噪输出恢复，此前全零 {}ms", self.muted / 48);
                }
                self.muted = 0;
                self.muted_logged = false;
            }
        }
        samples.extend(self.pending.drain(..full));
        if let Some(e) = error {
            self.drop_inst();
            self.shared.fail(&e);
        } else if self.muted >= MUTED_LOG && !self.muted_logged {
            self.muted_logged = true;
            log::warn!("Agora 降噪输入有声而输出持续为零 {}ms", self.muted / 48);
        }
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        if self.inst.is_some() {
            self.shared.0.armed.store(false, Ordering::SeqCst);
        }
    }
}
