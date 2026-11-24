use std::collections::VecDeque;
#[cfg(windows)]
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(windows)]
use tokio::sync::mpsc;

#[cfg(windows)]
use crate::audio::capture::{AudioUplink, Capture, CaptureEvent, PcmUplink};
use crate::audio::mic::{MicAction, MicCtl, MicStatus};
#[cfg(windows)]
use crate::share::bridge::agora::{Voice as AgoraVoice, voice_push_pcm};
#[cfg(windows)]
use crate::voice::{Prefs, Sink, VoiceEvent, prefs_get};

pub(super) const DEVICE_RETRY: Duration = Duration::from_secs(10);

pub(super) fn mic_retry_due(
    mic_ctl: &mut MicCtl,
    failed_at: &mut Option<Instant>,
    server_disabled: bool,
    now: Instant,
) -> Option<Vec<MicAction>> {
    let due = failed_at.is_some_and(|t| now.saturating_duration_since(t) >= DEVICE_RETRY);
    if !due {
        return None;
    }
    *failed_at = None;
    (!mic_ctl.muted() && !mic_ctl.running() && !server_disabled).then(|| mic_ctl.set_muted(false))
}

pub(super) trait MicHooks {
    fn start_capture(&mut self);
    fn stop_capture(&mut self) -> impl std::future::Future<Output = ()>;
    fn set_mic_mute(&mut self, muted: bool) -> Result<(), String>;
    fn report(&mut self, status: MicStatus, muted: bool, message: Option<String>);
}

pub(super) async fn drive_mic_actions<H: MicHooks>(
    actions: Vec<MicAction>,
    mic_ctl: &mut MicCtl,
    server_disabled: bool,
    hooks: &mut H,
) -> (Option<String>, bool) {
    let mut queue = VecDeque::from(actions);
    let mut first_err = None;
    let mut synced_mute = false;
    while let Some(a) = queue.pop_front() {
        match a {
            MicAction::Start => {
                hooks.stop_capture().await;
                hooks.start_capture();
            }
            MicAction::Stop => {
                hooks.stop_capture().await;
            }
            MicAction::Pause | MicAction::Resume => {
                let pause = a == MicAction::Pause;
                let mute = pause || server_disabled;
                let res = hooks.set_mic_mute(mute);
                synced_mute = true;
                if let Err(e) = &res
                    && first_err.is_none()
                {
                    first_err = Some(e.clone());
                }
                let next = mic_ctl.on_producer(pause, res);
                log::info!(
                    "OOPZ MicCtl::on_producer pause={pause} server_disabled={server_disabled} muted={} running={} next={next:?}",
                    mic_ctl.muted(),
                    mic_ctl.running()
                );
                queue.extend(next);
            }
            MicAction::Report(status, message) => {
                hooks.report(status, mic_ctl.muted(), message);
            }
        }
    }
    (first_err, synced_mute)
}

#[cfg(windows)]
struct OopzUplink;

#[cfg(windows)]
impl PcmUplink for OopzUplink {
    fn write_pcm(
        &self,
        pcm: &[i16],
        _duration: Duration,
        _level: u8,
        _skipped: u16,
    ) -> Result<(), String> {
        voice_push_pcm(pcm).map_err(|e| e.to_string())
    }
}

#[cfg(windows)]
pub(super) fn sync_muted_prefs(prefs: &Prefs, mic_ctl: &MicCtl) {
    if mic_ctl.muted()
        && let Ok(mut p) = prefs.lock()
    {
        p.muted = true;
    }
}

#[cfg(windows)]
pub(super) struct WinMicHooks<'a> {
    pub(super) voice: &'a mut AgoraVoice,
    pub(super) prefs: &'a Prefs,
    pub(super) cap_tx: &'a mpsc::UnboundedSender<CaptureEvent>,
    pub(super) cap_epoch: &'a mut u64,
    pub(super) mic_device: &'a mut Option<String>,
    pub(super) capture: &'a mut Option<Capture>,
    pub(super) sink: &'a Sink,
}

#[cfg(windows)]
impl MicHooks for WinMicHooks<'_> {
    fn start_capture(&mut self) {
        *self.cap_epoch += 1;
        *self.mic_device = None;
        let p = prefs_get(self.prefs);
        log::info!(
            "OOPZ 启动麦克风采集 epoch={} source={:?} denoise={}({:?}) gain={}",
            *self.cap_epoch,
            p.source,
            p.denoise.on(),
            p.denoise.mode(),
            p.gain.percent()
        );
        *self.capture = Some(Capture::start(
            p.source,
            p.gain,
            p.denoise,
            AudioUplink::Pcm(Arc::new(OopzUplink)),
            p.talk,
            *self.cap_epoch,
            self.cap_tx.clone(),
        ));
    }

    async fn stop_capture(&mut self) {
        if let Some(c) = self.capture.take() {
            let dropped = c.stop().await;
            log::info!(
                "OOPZ 停止麦克风采集 epoch={} dropped={dropped}",
                *self.cap_epoch
            );
        }
        *self.mic_device = None;
    }

    fn set_mic_mute(&mut self, muted: bool) -> Result<(), String> {
        let res = self.voice.set_mic_mute(muted).map_err(|e| e.to_string());
        match &res {
            Ok(()) => log::info!("OOPZ Agora set_mic_mute({muted}) 成功"),
            Err(e) => log::warn!("OOPZ Agora set_mic_mute({muted}) 失败：{e}"),
        }
        res
    }

    fn report(&mut self, status: MicStatus, muted: bool, message: Option<String>) {
        let (device, msg) = if status == MicStatus::Active {
            self.mic_device.clone_from(&message);
            (message, None)
        } else {
            (self.mic_device.clone(), message)
        };
        log::info!(
            "OOPZ 麦克风状态事件 status={status:?} muted={muted} device={device:?} message={msg:?}"
        );
        (self.sink)(VoiceEvent::Mic {
            status,
            muted,
            device,
            message: msg,
        });
    }
}
