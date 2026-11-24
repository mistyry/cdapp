use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use tokio::sync::mpsc;

use super::super::dsp::{FRAME_MS, RATE, audio_level, meter};
use super::super::mic::MicStatus;
use super::{AudioUplink, CaptureEvent, Frames, METER_EVERY, OpusUplink, PcmUplink, Talk};

pub(super) async fn pump(
    frames: Frames,
    uplink: AudioUplink,
    talk: Talk,
    epoch: u64,
    events: mpsc::UnboundedSender<CaptureEvent>,
) -> u64 {
    match uplink {
        AudioUplink::Opus(uplink) => pump_opus(frames, uplink, talk, epoch, events).await,
        AudioUplink::Pcm(uplink) => pump_pcm(frames, uplink, talk, epoch, events).await,
    }
}

async fn pump_opus(
    frames: Frames,
    uplink: Arc<dyn OpusUplink>,
    talk: Talk,
    epoch: u64,
    events: mpsc::UnboundedSender<CaptureEvent>,
) -> u64 {
    let fail = |message: String| {
        let _ = events.send(CaptureEvent::Failed {
            epoch,
            status: MicStatus::Error,
            message,
        });
    };
    let mut enc = match encoder() {
        Ok(e) => e,
        Err(e) => {
            fail(format!("Opus 编码器初始化失败：{e}"));
            return 0;
        }
    };
    let mut out = vec![0u8; 4000];
    let (mut reported, mut sent, mut n) = (0u64, 0u64, 0u32);
    let duration = Duration::from_millis(u64::from(FRAME_MS));
    loop {
        frames.ready.notified().await;
        while let Some((pcm, dropped)) = frames.pop(&mut reported) {
            if !talk.open() {
                continue;
            }
            let len = match enc.encode(&pcm, &mut out) {
                Ok(l) => l,
                Err(e) => {
                    fail(format!("Opus 编码失败：{e}"));
                    return sent;
                }
            };
            let level = audio_level(&pcm);
            let skipped = u16::try_from(dropped).unwrap_or(u16::MAX);
            if let Err(e) = uplink
                .write_opus(
                    Bytes::copy_from_slice(&out[..len]),
                    duration,
                    level,
                    skipped,
                )
                .await
            {
                log::debug!("音频发送失败：{e}");
            } else {
                sent += 1;
            }
            n = n.wrapping_add(1);
            if n % METER_EVERY == 0 {
                let _ = events.send(CaptureEvent::Level {
                    epoch,
                    level: meter(level),
                });
            }
        }
    }
}

async fn pump_pcm(
    frames: Frames,
    uplink: Arc<dyn PcmUplink>,
    talk: Talk,
    epoch: u64,
    events: mpsc::UnboundedSender<CaptureEvent>,
) -> u64 {
    let (mut reported, mut n) = (0u64, 0u32);
    let duration = Duration::from_millis(u64::from(FRAME_MS));
    loop {
        frames.ready.notified().await;
        while let Some((pcm, dropped)) = frames.pop(&mut reported) {
            if !talk.open() {
                continue;
            }
            let level = audio_level(&pcm);
            let skipped = u16::try_from(dropped).unwrap_or(u16::MAX);
            if let Err(e) = uplink.write_pcm(&pcm, duration, level, skipped) {
                log::debug!("音频发送失败：{e}");
            }
            n = n.wrapping_add(1);
            if n % METER_EVERY == 0 {
                let _ = events.send(CaptureEvent::Level {
                    epoch,
                    level: meter(level),
                });
            }
        }
    }
}

#[allow(clippy::missing_errors_doc)]
pub fn encoder() -> Result<opus::Encoder, opus::Error> {
    let mut enc = opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip)?;
    enc.set_bitrate(opus::Bitrate::Bits(64_000))?;
    enc.set_inband_fec(true)?;
    enc.set_packet_loss_perc(5)?;
    enc.set_dtx(true)?;
    Ok(enc)
}
