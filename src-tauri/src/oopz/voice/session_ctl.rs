use std::time::{Instant, SystemTime};

use super::health::on_wake;
use super::session::ConnectedSession;
use crate::audio::capture::CaptureEvent;
use crate::audio::mic::MicStatus;
use crate::audio::output::{OutputEvent, Playback};
use crate::error::AppError;
#[cfg(any(test, feature = "test-media"))]
use crate::voice::Lost;
#[cfg(any(test, feature = "test-media"))]
use crate::voice::health;
use crate::voice::{Ctl, EndReason, Outcome, VoiceEvent, deafen_prefs, mute_prefs, output_event};

impl ConnectedSession<'_> {
    pub(super) async fn on_ctl(&mut self, c: Ctl) -> Option<Outcome> {
        match c {
            Ctl::Leave => return Some(Outcome::End(EndReason::Left, None)),
            Ctl::Mute(muted, reply) => self.on_mute_ctl(muted, reply).await,
            Ctl::Deafen(on, reply) => self.on_deafen_ctl(on, reply).await,
            Ctl::Source(src) => {
                if let Ok(mut p) = self.prefs.lock() {
                    p.source = src;
                }
                let acts = self.mic_ctl.on_device_changed();
                let _ = self.apply_mic(acts).await;
            }
            Ctl::Output(o) => {
                if let Ok(mut p) = self.prefs.lock() {
                    p.output = o.clone();
                }
                if !self.deafened {
                    if let Some(p) = self.playback.take() {
                        p.stop().await;
                    }
                    self.out_epoch += 1;
                    self.playback = Some(Playback::start(
                        o,
                        self.mixer.clone(),
                        self.out_epoch,
                        self.out_tx.clone(),
                    ));
                }
            }
            Ctl::Volume(peer, percent) => {
                let clamped = percent.min(crate::audio::mixer::MAX_VOLUME);
                if let Ok(mut p) = self.prefs.lock() {
                    p.volumes.insert(peer.clone(), clamped);
                }
                if let Ok(mut m) = self.mixer.lock() {
                    m.set_volume(&peer, clamped);
                }
            }
            Ctl::PeerDenoise(peer, on) => {
                if let Ok(mut p) = self.prefs.lock() {
                    if on {
                        p.denoised.insert(peer.clone());
                    } else {
                        p.denoised.remove(&peer);
                    }
                }
                if let Ok(mut m) = self.mixer.lock() {
                    m.set_peer_denoise(&peer, on);
                }
            }
            Ctl::Master(percent) => {
                let clamped = percent.min(crate::audio::mixer::MAX_VOLUME);
                if let Ok(mut p) = self.prefs.lock() {
                    p.master = clamped;
                }
                if let Ok(mut m) = self.mixer.lock() {
                    m.set_master(clamped);
                }
            }
            Ctl::Wake => {
                return on_wake(
                    &mut self.health,
                    self.connected_at,
                    Instant::now(),
                    SystemTime::now(),
                )
                .map(Outcome::Lost);
            }
            #[cfg(any(test, feature = "test-media"))]
            Ctl::Fault(f) => {
                return Some(match f {
                    crate::voice::Fault::CloseSignal => Outcome::Lost(Lost {
                        message: "模拟语音连接断开".into(),
                        urgent: false,
                        stable: self.connected_at.elapsed() >= health::STABLE_AFTER,
                    }),
                    crate::voice::Fault::Sleep => Outcome::Lost(Lost {
                        message: "系统唤醒后重新连接".into(),
                        urgent: true,
                        stable: self.connected_at.elapsed() >= health::STABLE_AFTER,
                    }),
                    crate::voice::Fault::FailJoin => {
                        Outcome::End(EndReason::JoinFailed, Some("模拟加入失败".into()))
                    }
                });
            }
        }
        None
    }

    async fn on_mute_ctl(
        &mut self,
        muted: bool,
        reply: tokio::sync::oneshot::Sender<crate::error::AppResult<()>>,
    ) {
        if mute_prefs(self.prefs, muted) {
            self.deafened = false;
            if let Err(e) = self.voice.set_deafen(false) {
                log::warn!("OOPZ 取消静音连带恢复听筒 set_deafen(false) 失败：{e}");
            }
            self.ensure_playback();
        }
        if muted {
            self.failed_at = None;
        }
        let acts = self.mic_ctl.set_muted(muted);
        log::info!(
            "OOPZ 控制闭麦 muted={muted} server_disabled={} mic_muted={} running={} actions={acts:?}",
            self.server_disabled,
            self.mic_ctl.muted(),
            self.mic_ctl.running()
        );
        let err = self.sync_mic_change(acts, "同步").await;
        let eff_mute = self.effective_mute();
        let ds_res = self.send_voice_state();
        log::info!(
            "OOPZ 闭麦同步完成 eff_mute={eff_mute} deafened={} mic_muted={} running={} send_data={:?}",
            self.deafened,
            self.mic_ctl.muted(),
            self.mic_ctl.running(),
            ds_res.as_ref().err()
        );
        let _ = reply.send(err.map_or(Ok(()), |e| Err(AppError::Other(e))));
    }

    async fn on_deafen_ctl(
        &mut self,
        on: bool,
        reply: tokio::sync::oneshot::Sender<crate::error::AppResult<()>>,
    ) {
        let change = deafen_prefs(self.prefs, on);
        self.deafened = on;
        let mut err = self.voice.set_deafen(on).err().map(|e| {
            let msg = e.to_string();
            log::warn!("OOPZ set_deafen({on}) 失败：{msg}");
            msg
        });
        log::info!("OOPZ 控制关耳机 deafened={on} mic_change={change:?}");
        if on {
            if let Some(p) = self.playback.take() {
                p.stop().await;
            }
            if let Ok(mut m) = self.mixer.lock() {
                m.clear_all();
            }
            (self.sink)(output_event(true, false, None, None));
        } else {
            self.ensure_playback();
        }
        if let Some(muted) = change {
            if muted {
                self.failed_at = None;
            }
            let acts = self.mic_ctl.set_muted(muted);
            log::info!(
                "OOPZ 听筒联动闭麦 muted={muted} server_disabled={} mic_muted={} running={} actions={acts:?}",
                self.server_disabled,
                self.mic_ctl.muted(),
                self.mic_ctl.running()
            );
            let mic_err = self.sync_mic_change(acts, "听筒联动").await;
            if err.is_none() {
                err = mic_err;
            }
        }
        let eff_mute = self.effective_mute();
        let ds_res = self.send_voice_state();
        log::info!(
            "OOPZ 关耳机同步完成 eff_mute={eff_mute} deafened={} mic_muted={} running={} send_data={:?}",
            self.deafened,
            self.mic_ctl.muted(),
            self.mic_ctl.running(),
            ds_res.as_ref().err()
        );
        let _ = reply.send(err.map_or(Ok(()), |e| Err(AppError::Other(e))));
    }

    pub(super) async fn on_capture_event(&mut self, ev: CaptureEvent) {
        match ev {
            CaptureEvent::Started { epoch, device } if epoch == self.cap_epoch => {
                self.failed_at = None;
                let acts = self.mic_ctl.on_started(Some(device.clone()));
                log::info!(
                    "OOPZ CaptureEvent::Started epoch={epoch} device={device} mic_muted={} running={} actions={acts:?}",
                    self.mic_ctl.muted(),
                    self.mic_ctl.running()
                );
                let _ = self.apply_mic(acts).await;
            }
            CaptureEvent::Failed {
                epoch,
                status,
                message,
            } if epoch == self.cap_epoch => {
                self.failed_at = matches!(status, MicStatus::NoDevice | MicStatus::DeviceLost)
                    .then(Instant::now);
                let acts = self.mic_ctl.on_failed(status, message.clone());
                log::warn!(
                    "OOPZ CaptureEvent::Failed epoch={epoch} status={status:?} message={message} retry_armed={} mic_muted={} running={} actions={acts:?}",
                    self.failed_at.is_some(),
                    self.mic_ctl.muted(),
                    self.mic_ctl.running()
                );
                let _ = self.apply_mic(acts).await;
            }
            CaptureEvent::Level { epoch, level } if epoch == self.cap_epoch => {
                (self.sink)(VoiceEvent::MicLevel { level });
            }
            _ => {}
        }
    }

    pub(super) fn on_output_event(&self, ev: OutputEvent) {
        match ev {
            OutputEvent::Started { epoch, device } if epoch == self.out_epoch => {
                (self.sink)(output_event(self.deafened, true, Some(device), None));
            }
            OutputEvent::Failed { epoch, message } if epoch == self.out_epoch => {
                (self.sink)(output_event(self.deafened, false, None, Some(message)));
            }
            _ => {}
        }
    }
}
