use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Device, ErrorKind, SampleFormat, StreamConfig};
use serde::Serialize;
use tokio::sync::mpsc;

use super::super::denoise::Denoise;
use super::super::dsp::{Gain, RATE};
use super::super::mic::MicStatus;
use super::chain::Chain;
use super::{CaptureEvent, Frames, OPEN_TIMEOUT};

pub(crate) const RESTORE_PROBE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InputDevice {
    pub id: String,
    pub name: String,
    pub default: bool,
}

#[allow(clippy::missing_errors_doc)]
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

pub(super) enum Signal {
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

pub(super) fn pick_device<D>(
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

pub(super) enum Next {
    Lost(cpal::Error),
    Fail(MicStatus, String),
}

pub(super) fn classify(sig: Signal) -> Option<Next> {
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
pub(super) fn run_device(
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
