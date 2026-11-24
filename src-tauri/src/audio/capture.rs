use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, ErrorKind, SampleFormat, StreamConfig};
use serde::Serialize;
use tokio::sync::{Notify, mpsc, oneshot};

use super::denoise::{Denoise, Stage};
#[cfg(any(test, feature = "test-media"))]
use super::dsp::FRAME_SAMPLES;
use super::dsp::{
    Bounded, FRAME_MS, Framer, Gain, RATE, Resampler, ZeroProbe, audio_level, meter, mixdown,
};
use super::mic::MicStatus;

#[async_trait::async_trait]
pub trait OpusUplink: Send + Sync {
    /// # Errors
    ///
    /// 发送编码帧失败时返回错误。
    async fn write_opus(
        &self,
        frame: Bytes,
        duration: Duration,
        level: u8,
        skipped: u16,
    ) -> Result<(), String>;
}

pub trait PcmUplink: Send + Sync {
    /// # Errors
    ///
    /// 发送原始音频帧失败时返回错误。
    fn write_pcm(
        &self,
        pcm: &[i16],
        duration: Duration,
        level: u8,
        skipped: u16,
    ) -> Result<(), String>;
}

#[derive(Clone)]
pub enum AudioUplink {
    Opus(Arc<dyn OpusUplink>),
    Pcm(Arc<dyn PcmUplink>),
}

pub const QUEUE_FRAMES: usize = 5;
const ZERO_WINDOW: usize = RATE as usize * 3 / 2;
const METER_EVERY: u32 = 4;
const OPEN_TIMEOUT: Duration = Duration::from_secs(5);

static LIVE_THREADS: AtomicUsize = AtomicUsize::new(0);

#[must_use]
pub fn live_captures() -> usize {
    LIVE_THREADS.load(Ordering::SeqCst)
}

#[derive(Debug, Clone)]
pub struct Talk(Arc<AtomicBool>);

impl Default for Talk {
    fn default() -> Self {
        Self(Arc::new(AtomicBool::new(true)))
    }
}

impl Talk {
    #[must_use]
    pub fn open(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    pub fn set(&self, open: bool) {
        self.0.store(open, Ordering::Relaxed);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputDevice {
    pub id: String,
    pub name: String,
    pub default: bool,
}

/// # Errors
///
/// 系统无法枚举设备时返回错误。
pub fn input_devices() -> Result<Vec<InputDevice>, String> {
    let host = cpal::default_host();
    let default = host
        .default_input_device()
        .and_then(|d| d.id().ok())
        .map(|id| id.to_string());
    let list = host.input_devices().map_err(|e| e.to_string())?;
    Ok(list
        .filter_map(|d| {
            let id = d.id().ok()?.to_string();
            let name = d
                .description()
                .map_or_else(|_| d.to_string(), |x| x.name().to_owned());
            Some(InputDevice {
                default: default.as_deref() == Some(id.as_str()),
                id,
                name,
            })
        })
        .collect())
}

#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Device(Option<String>),
    #[cfg(any(test, feature = "test-media"))]
    Tone(f32),
    #[cfg(any(test, feature = "test-media"))]
    Marked(f32, f32),
    #[cfg(any(test, feature = "test-media"))]
    Noisy(f32),
}

#[cfg(any(test, feature = "test-media"))]
pub const MARK_PERIOD_MS: u64 = 2000;
#[cfg(any(test, feature = "test-media"))]
pub const MARK_MS: u64 = 120;
#[cfg(any(test, feature = "test-media"))]
pub const MARK_STEPS: u64 = 4;
#[cfg(any(test, feature = "test-media"))]
pub const MARK_STEP_HZ: f32 = 150.0;

#[cfg(any(test, feature = "test-media"))]
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn mark_freq(mark: f32, wall_ms: u64) -> f32 {
    mark + (wall_ms / MARK_PERIOD_MS % MARK_STEPS) as f32 * MARK_STEP_HZ
}

#[derive(Debug, Clone, PartialEq)]
pub enum CaptureEvent {
    Started {
        epoch: u64,
        device: String,
    },
    Failed {
        epoch: u64,
        status: MicStatus,
        message: String,
    },
    Level {
        epoch: u64,
        level: u8,
    },
}

#[derive(Clone)]
struct Frames {
    queue: Arc<Mutex<Bounded<Vec<i16>>>>,
    ready: Arc<Notify>,
}

impl Frames {
    fn new() -> Self {
        Self {
            queue: Arc::new(Mutex::new(Bounded::new(QUEUE_FRAMES))),
            ready: Arc::new(Notify::new()),
        }
    }

    fn push(&self, frames: Vec<Vec<i16>>) {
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

    fn pop(&self, reported: &mut u64) -> Option<(Vec<i16>, u64)> {
        let mut q = self.queue.lock().ok()?;
        let f = q.pop()?;
        let dropped = q.dropped() - *reported;
        *reported = q.dropped();
        Some((f, dropped))
    }
}

pub struct Capture {
    stop: Arc<AtomicBool>,
    wake: std::sync::mpsc::Sender<()>,
    released: oneshot::Receiver<()>,
    sender: tauri::async_runtime::JoinHandle<u64>,
    frames: Frames,
    pub epoch: u64,
}

impl Capture {
    #[must_use]
    pub fn start(
        source: Source,
        gain: Gain,
        denoise: Denoise,
        uplink: AudioUplink,
        talk: Talk,
        epoch: u64,
        events: mpsc::UnboundedSender<CaptureEvent>,
    ) -> Self {
        let frames = Frames::new();
        let stop = Arc::new(AtomicBool::new(false));
        let (wake, wait) = std::sync::mpsc::channel();
        let (released_tx, released) = oneshot::channel();
        {
            let (frames, stop, tx) = (frames.clone(), stop.clone(), events.clone());
            let spawned = std::thread::Builder::new()
                .name("mic-capture".into())
                .spawn(move || {
                    LIVE_THREADS.fetch_add(1, Ordering::SeqCst);
                    match source {
                        #[cfg(any(test, feature = "test-media"))]
                        Source::Tone(freq) => {
                            run_tone(freq, None, &gain, &frames, &stop, &wait, epoch, &tx);
                        }
                        #[cfg(any(test, feature = "test-media"))]
                        Source::Marked(freq, mark) => {
                            run_tone(freq, Some(mark), &gain, &frames, &stop, &wait, epoch, &tx);
                        }
                        #[cfg(any(test, feature = "test-media"))]
                        Source::Noisy(freq) => {
                            run_noisy(freq, &gain, &denoise, &frames, &stop, &wait, epoch, &tx);
                        }
                        Source::Device(id) => {
                            run_device(
                                id.as_deref(),
                                &gain,
                                &denoise,
                                &frames,
                                &stop,
                                &wait,
                                epoch,
                                &tx,
                            );
                        }
                    }
                    LIVE_THREADS.fetch_sub(1, Ordering::SeqCst);
                    let _ = released_tx.send(());
                });
            if let Err(e) = spawned {
                let _ = events.send(CaptureEvent::Failed {
                    epoch,
                    status: MicStatus::Error,
                    message: format!("无法启动采集线程：{e}"),
                });
            }
        }
        let sender = tauri::async_runtime::spawn(pump(frames.clone(), uplink, talk, epoch, events));
        Self {
            stop,
            wake,
            released,
            sender,
            frames,
            epoch,
        }
    }

    #[cfg(test)]
    #[must_use]
    pub fn stuck() -> Self {
        let (wake, wait) = std::sync::mpsc::channel();
        let (released_tx, released) = oneshot::channel::<()>();
        std::mem::forget((wait, released_tx));
        Self {
            stop: Arc::new(AtomicBool::new(false)),
            wake,
            released,
            sender: tauri::async_runtime::spawn(async { 0 }),
            frames: Frames::new(),
            epoch: 0,
        }
    }

    pub async fn stop(self) -> u64 {
        let epoch = self.epoch;
        self.stop.store(true, Ordering::SeqCst);
        let _ = self.wake.send(());
        if tokio::time::timeout(Duration::from_secs(2), self.released)
            .await
            .is_err()
        {
            log::warn!("采集线程未在时限内退出 epoch={epoch}");
        }
        self.sender.abort();
        let dropped = self.frames.queue.lock().map_or(0, |q| q.dropped());
        log::info!("麦克风采集已停止 epoch={epoch} dropped={dropped}");
        dropped
    }
}

async fn pump(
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

/// # Errors
///
/// libopus 拒绝参数时返回错误。
pub fn encoder() -> Result<opus::Encoder, opus::Error> {
    let mut enc = opus::Encoder::new(RATE, opus::Channels::Mono, opus::Application::Voip)?;
    enc.set_bitrate(opus::Bitrate::Bits(64_000))?;
    enc.set_inband_fec(true)?;
    enc.set_packet_loss_perc(5)?;
    enc.set_dtx(true)?;
    Ok(enc)
}

#[cfg(any(test, feature = "test-media"))]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
#[allow(clippy::too_many_arguments)]
fn run_tone(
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

#[cfg(any(test, feature = "test-media"))]
#[allow(clippy::too_many_arguments, clippy::cast_possible_truncation)]
fn run_noisy(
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

struct Chain {
    channels: usize,
    gain: Gain,
    resampler: Resampler,
    denoise: Stage,
    framer: Framer,
    probe: ZeroProbe,
    reported: bool,
}

impl Chain {
    fn new(rate: u32, channels: usize, gain: Gain, denoise: &Denoise) -> Self {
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

    fn feed(&mut self, data: &[f32], frames: &Frames) -> bool {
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

enum Signal {
    Error(cpal::Error),
    Silent,
}

fn status_of(kind: ErrorKind) -> MicStatus {
    match kind {
        ErrorKind::PermissionDenied => MicStatus::Denied,
        ErrorKind::DeviceNotAvailable | ErrorKind::HostUnavailable => MicStatus::NoDevice,
        _ => MicStatus::Error,
    }
}

fn pick_device<D>(
    id: Option<&str>,
    by_id: impl FnOnce(&str) -> Option<D>,
    default: impl FnOnce() -> Option<D>,
) -> Result<(D, bool), (MicStatus, String)> {
    if let Some(d) = id.and_then(by_id) {
        return Ok((d, false));
    }
    default()
        .map(|d| (d, id.is_some()))
        .ok_or((MicStatus::NoDevice, "没有可用的麦克风".into()))
}

enum Next {
    Lost(cpal::Error),
    Fail(MicStatus, String),
}

fn classify(sig: Signal) -> Option<Next> {
    match sig {
        #[cfg(target_os = "macos")]
        Signal::Silent => Some(Next::Fail(
            MicStatus::Denied,
            "麦克风没有输入。请在系统设置中允许 cdapp 使用麦克风".into(),
        )),
        #[cfg(not(target_os = "macos"))]
        Signal::Silent => {
            log::warn!("麦克风连续 1.5s 采样全零，继续保持采集");
            None
        }
        Signal::Error(e) => {
            let kind = e.kind();
            match kind {
                ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated => {
                    log::warn!("麦克风流断开 kind={kind:?} error={e}");
                    Some(Next::Lost(e))
                }
                ErrorKind::DeviceChanged | ErrorKind::Xrun => {
                    log::debug!("麦克风流事件 kind={kind:?} error={e}");
                    None
                }
                ErrorKind::PermissionDenied => {
                    log::warn!("麦克风流权限被拒绝 kind={kind:?} error={e}");
                    Some(Next::Fail(
                        MicStatus::Denied,
                        format!("麦克风权限被拒绝：{e}"),
                    ))
                }
                _ => {
                    log::warn!("麦克风流错误 kind={kind:?} error={e}");
                    None
                }
            }
        }
    }
}

fn chosen_back(chosen: Option<&str>) -> bool {
    chosen.is_some_and(|c| find_device(Some(c)).is_ok_and(|(_, fell_back)| !fell_back))
}

pub(crate) const RESTORE_PROBE: Duration = Duration::from_secs(2);

fn find_device(id: Option<&str>) -> Result<(Device, bool), (MicStatus, String)> {
    let host = cpal::default_host();
    pick_device(
        id,
        |id| {
            id.parse::<cpal::DeviceId>()
                .ok()
                .and_then(|parsed| host.device_by_id(&parsed))
        },
        || host.default_input_device(),
    )
}

fn device_name(d: &Device) -> String {
    d.description()
        .map_or_else(|_| d.to_string(), |x| x.name().to_owned())
}

fn open(
    device: &Device,
    gain: &Gain,
    denoise: &Denoise,
    frames: &Frames,
    signal: &std::sync::mpsc::Sender<Signal>,
) -> Result<cpal::Stream, (MicStatus, String)> {
    let fail = |e: cpal::Error| (status_of(e.kind()), format!("无法打开麦克风：{e}"));
    let cfg = device.default_input_config().map_err(fail)?;
    let cfg = device
        .supported_input_configs()
        .ok()
        .and_then(|mut it| {
            it.find(|r| {
                r.channels() == cfg.channels()
                    && r.sample_format() == cfg.sample_format()
                    && r.min_sample_rate() <= RATE
                    && r.max_sample_rate() >= RATE
            })
        })
        .map_or(cfg, |r| r.with_sample_rate(RATE));
    let config: StreamConfig = cfg.config();
    let mut chain = Chain::new(
        config.sample_rate,
        usize::from(config.channels.max(1)),
        gain.clone(),
        denoise,
    );
    let (frames, on_silent) = (frames.clone(), signal.clone());
    let mut scratch: Vec<f32> = Vec::new();
    macro_rules! build {
        ($t:ty) => {{
            let err = signal.clone();
            device.build_input_stream::<$t, _, _>(
                config,
                move |d: &[$t], _| {
                    scratch.clear();
                    scratch.extend(
                        d.iter()
                            .map(|&s| <f32 as cpal::FromSample<$t>>::from_sample_(s)),
                    );
                    if chain.feed(&scratch, &frames) {
                        let _ = on_silent.send(Signal::Silent);
                    }
                },
                move |e| {
                    let _ = err.send(Signal::Error(e));
                },
                Some(OPEN_TIMEOUT),
            )
        }};
    }
    let stream = match cfg.sample_format() {
        SampleFormat::F32 => build!(f32),
        SampleFormat::I16 => build!(i16),
        SampleFormat::I32 => build!(i32),
        SampleFormat::U16 => build!(u16),
        SampleFormat::U8 => build!(u8),
        SampleFormat::I8 => build!(i8),
        f => return Err((MicStatus::Error, format!("不支持的样本格式 {f:?}"))),
    }
    .map_err(fail)?;
    log::info!(
        "打开麦克风设备 device={} sample_rate={} channels={} sample_format={:?}",
        device_name(device),
        config.sample_rate,
        config.channels,
        cfg.sample_format()
    );
    stream.play().map_err(fail)?;
    Ok(stream)
}

#[allow(clippy::too_many_arguments)]
fn run_device(
    id: Option<&str>,
    gain: &Gain,
    denoise: &Denoise,
    frames: &Frames,
    stop: &AtomicBool,
    wait: &std::sync::mpsc::Receiver<()>,
    epoch: u64,
    events: &mpsc::UnboundedSender<CaptureEvent>,
) {
    let failed = |status, message: String| {
        log::warn!("麦克风采集失败 epoch={epoch} status={status:?} message={message}");
        let _ = events.send(CaptureEvent::Failed {
            epoch,
            status,
            message,
        });
    };
    let chosen = id.map(str::to_owned);
    let mut target = chosen.clone();
    let mut restored = false;
    loop {
        let (sig_tx, sig_rx) = std::sync::mpsc::channel();
        let device = match find_device(target.as_deref()) {
            Ok((d, fell_back)) => {
                let resolved = device_name(&d);
                log::info!("麦克风设备选定 epoch={epoch} device={resolved} fell_back={fell_back}");
                if fell_back {
                    log::warn!("所选麦克风不可用，改用系统默认设备 {resolved}");
                    target = None;
                }
                d
            }
            Err((status, message)) => return failed(status, message),
        };
        let stream = match open(&device, gain, denoise, frames, &sig_tx) {
            Ok(s) => s,
            Err((status, message)) => return failed(status, message),
        };
        let started_device = device_name(&device);
        log::info!("麦克风采集已启动 epoch={epoch} device={started_device}");
        let _ = events.send(CaptureEvent::Started {
            epoch,
            device: started_device,
        });
        if restored {
            log::info!("所选麦克风已恢复，切回该设备");
            restored = false;
        }
        let mut last_probe = std::time::Instant::now();
        let lost = loop {
            if stop.load(Ordering::SeqCst) {
                return;
            }
            if target.is_none() && last_probe.elapsed() >= RESTORE_PROBE {
                last_probe = std::time::Instant::now();
                if chosen_back(chosen.as_deref()) {
                    target.clone_from(&chosen);
                    restored = true;
                    break None;
                }
            }
            denoise.maintain();
            if !matches!(
                wait.recv_timeout(Duration::from_millis(100)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) {
                return;
            }
            match sig_rx.try_recv().ok().and_then(classify) {
                Some(Next::Lost(e)) => break Some(e),
                Some(Next::Fail(status, message)) => {
                    drop(stream);
                    return failed(status, message);
                }
                None => {}
            }
        };
        drop(stream);
        let Some(lost) = lost else {
            continue;
        };
        log::warn!("麦克风 {} 断开：{lost}", device_name(&device));
        if target.is_none() {
            if chosen_back(chosen.as_deref()) {
                target.clone_from(&chosen);
                restored = true;
                continue;
            }
            if find_device(None).is_ok() {
                log::info!("改用新的系统默认麦克风");
                continue;
            }
            log::warn!("没有可用的麦克风，停止采集");
            return failed(MicStatus::DeviceLost, format!("麦克风已断开：{lost}"));
        }
        target = None;
    }
}

#[cfg(test)]
mod tests {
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
                level: meter(want_level),
            }
        );

        let sent = uplink.frames.lock().unwrap().clone();
        assert!(sent.len() >= 4);
        assert_eq!(sent[0].1, Duration::from_millis(u64::from(FRAME_MS)));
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
                level: meter(want_level),
            }
        );

        let sent = uplink.frames.lock().unwrap().clone();
        assert!(sent.len() >= 4);
        assert_eq!(sent[0].0, sample);
        assert_eq!(sent[0].1, Duration::from_millis(u64::from(FRAME_MS)));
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
                level: meter(want_level),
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
}
