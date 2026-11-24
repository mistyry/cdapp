use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::sync::mpsc;

use super::super::denoise::Denoise;
use super::super::dsp::{FRAME_MS, FRAME_SAMPLES, Framer, Gain, RATE};
use super::chain::Chain;
use super::{CaptureEvent, Frames, MARK_MS, MARK_PERIOD_MS, mark_freq};

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::too_many_arguments
)]
pub(super) fn run_tone(
    freq: f32,
    mark: Option<f32>,
    gain: &Gain,
    frames: &Frames,
    stop: &AtomicBool,
    wait: &std::sync::mpsc::Receiver<()>,
    epoch: u64,
    events: &mpsc::UnboundedSender<CaptureEvent>,
) {
    let _ = events.send(CaptureEvent::Started {
        epoch,
        device: format!("合成音 {freq} Hz"),
    });
    let mut splitter = Framer::default();
    let mut i: u64 = 0;
    let start = std::time::Instant::now();
    let wall0 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0);
    let mut phase = 0.0f64;
    let mut k: u32 = 0;
    while !stop.load(Ordering::SeqCst) {
        let mut chunk: Vec<f32> = (0..FRAME_SAMPLES)
            .map(|_| {
                let ms = wall0 + i as f64 * 1000.0 / f64::from(RATE);
                i += 1;
                let f = match mark {
                    Some(m) if (ms as u64) % MARK_PERIOD_MS < MARK_MS => mark_freq(m, ms as u64),
                    _ => freq,
                };
                phase += 2.0 * std::f64::consts::PI * f64::from(f) / f64::from(RATE);
                (0.3 * phase.sin()) as f32
            })
            .collect();
        gain.apply(&mut chunk);
        frames.push(splitter.push(&chunk));
        k += 1;
        let due = start + Duration::from_millis(u64::from(FRAME_MS) * u64::from(k));
        let now = std::time::Instant::now();
        if due > now
            && !matches!(
                wait.recv_timeout(due - now),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            )
        {
            break;
        }
    }
}

#[allow(clippy::too_many_arguments, clippy::cast_possible_truncation)]
pub(super) fn run_noisy(
    freq: f32,
    gain: &Gain,
    denoise: &Denoise,
    frames: &Frames,
    stop: &AtomicBool,
    wait: &std::sync::mpsc::Receiver<()>,
    epoch: u64,
    events: &mpsc::UnboundedSender<CaptureEvent>,
) {
    let _ = events.send(CaptureEvent::Started {
        epoch,
        device: format!("噪声加 {freq} Hz"),
    });
    let mut chain = Chain::new(RATE, 1, gain.clone(), denoise);
    let start = std::time::Instant::now();
    let (mut seed, mut phase, mut k) = (1u32, 0.0f64, 0u32);
    while !stop.load(Ordering::SeqCst) {
        denoise.maintain();
        let chunk: Vec<f32> = (0..RATE as usize / 100)
            .map(|_| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let n = (f64::from(seed) / f64::from(u32::MAX) - 0.5) * 0.2;
                phase += 2.0 * std::f64::consts::PI * f64::from(freq) / f64::from(RATE);
                (n + 0.05 * phase.sin()) as f32
            })
            .collect();
        chain.feed(&chunk, frames);
        k += 1;
        let due = start + Duration::from_millis(10 * u64::from(k));
        let now = std::time::Instant::now();
        if due > now
            && !matches!(
                wait.recv_timeout(due - now),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            )
        {
            break;
        }
    }
}
