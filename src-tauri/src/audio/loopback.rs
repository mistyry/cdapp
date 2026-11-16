use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, ErrorKind, SampleFormat, StreamConfig};

use super::denoise::Denoise;
use super::dsp::{
    FRAME_SAMPLES, Framer, Gain, RATE, Resampler, audio_level, meter, mixdown, soft_limit,
};

const MAX_BUFFER: usize = RATE as usize / 5;
const PULL: usize = RATE as usize / 100;
const METER_INTERVAL: Duration = Duration::from_millis(60);

pub struct Loopback {
    stop: Arc<AtomicBool>,
    master: Arc<AtomicU16>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Loopback {
    #[must_use]
    pub fn start(
        input: Option<String>,
        output: Option<String>,
        gain: Gain,
        denoise: Denoise,
        master: u16,
        on_level: impl Fn(u8) + Send + 'static,
        on_fail: impl Fn(String) + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let master = Arc::new(AtomicU16::new(master));
        let (st, ms) = (stop.clone(), master.clone());
        let thread = std::thread::Builder::new()
            .name("mic-test".into())
            .spawn(move || {
                if let Err(e) = run(
                    input.as_deref(),
                    output.as_deref(),
                    &gain,
                    &denoise,
                    &ms,
                    &st,
                    &on_level,
                ) {
                    on_fail(e);
                }
            })
            .ok();
        Self {
            stop,
            master,
            thread,
        }
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    pub fn set_master(&self, percent: u16) {
        self.master.store(percent, Ordering::Relaxed);
    }

    #[must_use]
    pub fn finished(&self) -> bool {
        self.thread
            .as_ref()
            .is_none_or(std::thread::JoinHandle::is_finished)
    }
}

impl Drop for Loopback {
    fn drop(&mut self) {
        self.stop();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn pick(id: Option<&str>, input: bool) -> Option<Device> {
    let host = cpal::default_host();
    id.and_then(|id| id.parse::<cpal::DeviceId>().ok())
        .and_then(|id| host.device_by_id(&id))
        .or_else(|| {
            if input {
                host.default_input_device()
            } else {
                host.default_output_device()
            }
        })
}

fn config_of(
    default: cpal::SupportedStreamConfig,
    ranges: Option<impl Iterator<Item = cpal::SupportedStreamConfigRange>>,
) -> cpal::SupportedStreamConfig {
    ranges
        .and_then(|mut it| {
            it.find(|r| {
                r.channels() == default.channels()
                    && r.sample_format() == default.sample_format()
                    && r.min_sample_rate() <= RATE
                    && r.max_sample_rate() >= RATE
            })
        })
        .map_or(default, |r| r.with_sample_rate(RATE))
}

type Shared = Arc<Mutex<VecDeque<f32>>>;
type Errors = std::sync::mpsc::Sender<(&'static str, cpal::Error)>;

fn run(
    input: Option<&str>,
    output: Option<&str>,
    gain: &Gain,
    denoise: &Denoise,
    master: &Arc<AtomicU16>,
    stop: &AtomicBool,
    on_level: &dyn Fn(u8),
) -> Result<(), String> {
    if stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    let buffer: Shared = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_BUFFER)));
    let level = Arc::new(AtomicU8::new(127));
    let (err_tx, err_rx) = std::sync::mpsc::channel();

    let mic = pick(input, true).ok_or("没有可用的麦克风")?;
    let spk = pick(output, false).ok_or("没有可用的扬声器")?;
    let in_stream = open_input(&mic, gain, denoise, &buffer, &level, &err_tx)
        .map_err(|e| format!("无法打开麦克风：{e}"))?;
    if stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    let out_stream =
        open_output(&spk, master, &buffer, &err_tx).map_err(|e| format!("无法打开扬声器：{e}"))?;

    while !stop.load(Ordering::SeqCst) {
        std::thread::sleep(METER_INTERVAL);
        denoise.maintain();
        on_level(meter(level.swap(127, Ordering::Relaxed)));
        if let Ok((what, e)) = err_rx.try_recv() {
            match e.kind() {
                ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated => {
                    return Err(format!("{what}已断开"));
                }
                ErrorKind::DeviceChanged | ErrorKind::Xrun => {}
                _ => log::warn!("麦克风测试{what}流错误：{e}"),
            }
        }
    }
    drop((in_stream, out_stream));
    on_level(0);
    Ok(())
}

#[allow(clippy::cast_possible_truncation)]
fn open_input(
    mic: &Device,
    gain: &Gain,
    denoise: &Denoise,
    buffer: &Shared,
    level: &Arc<AtomicU8>,
    errors: &Errors,
) -> Result<cpal::Stream, String> {
    let cfg = config_of(
        mic.default_input_config().map_err(|e| e.to_string())?,
        mic.supported_input_configs().ok(),
    );
    let conf: StreamConfig = cfg.config();
    let ch = usize::from(conf.channels.max(1));
    let mut rs = Resampler::new(conf.sample_rate, RATE);
    let mut stage = denoise.stage();
    let mut framer = Framer::default();
    let mut enc = super::capture::encoder().map_err(|e| e.to_string())?;
    let mut dec = opus::Decoder::new(RATE, opus::Channels::Mono).map_err(|e| e.to_string())?;
    let mut packet = vec![0u8; 4000];
    let mut decoded = vec![0i16; FRAME_SAMPLES];
    let (buf, lv, gain) = (buffer.clone(), level.clone(), gain.clone());
    let mut scratch: Vec<f32> = Vec::new();
    let mut on_input = move |data: &[f32]| {
        let mut mono = mixdown(data, ch);
        gain.apply(&mut mono);
        let mut out = rs.process(&mono);
        stage.process(&mut out);
        for pcm in framer.push(&out) {
            lv.fetch_min(audio_level(&pcm), Ordering::Relaxed);
            let n = match enc
                .encode(&pcm, &mut packet)
                .and_then(|len| dec.decode(&packet[..len], &mut decoded, false))
            {
                Ok(n) => n,
                Err(e) => {
                    log::debug!("麦克风测试编解码失败：{e}");
                    continue;
                }
            };
            if let Ok(mut b) = buf.lock() {
                b.extend(decoded[..n].iter().map(|&s| f32::from(s) / 32768.0));
                let over = b.len().saturating_sub(MAX_BUFFER);
                b.drain(..over);
            }
        }
    };
    macro_rules! build {
        ($t:ty) => {{
            let err = errors.clone();
            mic.build_input_stream::<$t, _, _>(
                conf,
                move |d: &[$t], _| {
                    scratch.clear();
                    scratch.extend(
                        d.iter()
                            .map(|&s| <f32 as cpal::FromSample<$t>>::from_sample_(s)),
                    );
                    on_input(&scratch);
                },
                move |e| {
                    let _ = err.send(("麦克风", e));
                },
                None,
            )
        }};
    }
    let stream = match cfg.sample_format() {
        SampleFormat::F32 => build!(f32),
        SampleFormat::I16 => build!(i16),
        SampleFormat::I32 => build!(i32),
        SampleFormat::U16 => build!(u16),
        f => return Err(format!("不支持的样本格式 {f:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

fn open_output(
    spk: &Device,
    master: &Arc<AtomicU16>,
    buffer: &Shared,
    errors: &Errors,
) -> Result<cpal::Stream, String> {
    let cfg = config_of(
        spk.default_output_config().map_err(|e| e.to_string())?,
        spk.supported_output_configs().ok(),
    );
    let conf: StreamConfig = cfg.config();
    let ch = usize::from(conf.channels.max(1));
    let mut rs = Resampler::new(RATE, conf.sample_rate);
    let (buf, ms) = (buffer.clone(), master.clone());
    let mut pending: VecDeque<f32> = VecDeque::new();
    let mut chunk = vec![0.0f32; PULL];
    let mut fill = move |out: &mut [f32]| {
        let frames = out.len() / ch;
        while pending.len() < frames {
            chunk.fill(0.0);
            if let Ok(mut b) = buf.lock() {
                let n = b.len().min(PULL);
                for (d, s) in chunk.iter_mut().zip(b.drain(..n)) {
                    *d = s;
                }
            }
            let g = f32::from(ms.load(Ordering::Relaxed)) / 100.0;
            for x in &mut chunk {
                *x = soft_limit(*x * g);
            }
            pending.extend(rs.process(&chunk));
        }
        for (frame, s) in out.chunks_mut(ch).zip(pending.drain(..frames)) {
            frame.fill(s);
        }
    };
    let mut mix: Vec<f32> = Vec::new();
    macro_rules! build {
        ($t:ty) => {{
            let err = errors.clone();
            spk.build_output_stream::<$t, _, _>(
                conf,
                move |d: &mut [$t], _| {
                    mix.resize(d.len(), 0.0);
                    fill(&mut mix);
                    for (o, &s) in d.iter_mut().zip(mix.iter()) {
                        *o = <$t as cpal::FromSample<f32>>::from_sample_(s);
                    }
                },
                move |e| {
                    let _ = err.send(("扬声器", e));
                },
                None,
            )
        }};
    }
    let stream = match cfg.sample_format() {
        SampleFormat::F32 => build!(f32),
        SampleFormat::I16 => build!(i16),
        SampleFormat::I32 => build!(i32),
        SampleFormat::U16 => build!(u16),
        f => return Err(format!("不支持的样本格式 {f:?}")),
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}
