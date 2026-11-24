use super::{
    AppResult, AudioUplink, Capture, CaptureEvent, DEVICE_RETRY, Instant, MicAction, MicCtl,
    MicStatus, Prefs, Signal, Sink, Value, VoiceEvent, json, mpsc, oneshot, parse_peer_patch,
    prefs_get,
};

pub(super) type ProducerOp = (bool, Option<oneshot::Sender<AppResult<()>>>);

pub(super) type ProducerDone = (bool, Result<(), String>);

pub(super) fn producer_queue(
    signal: Signal,
    producer_id: String,
    done: mpsc::UnboundedSender<ProducerDone>,
) -> mpsc::UnboundedSender<ProducerOp> {
    let (tx, mut rx) = mpsc::unbounded_channel::<ProducerOp>();
    tauri::async_runtime::spawn(async move {
        while let Some((paused, reply)) = rx.recv().await {
            let method = if paused {
                "pauseProducer"
            } else {
                "resumeProducer"
            };
            let r = signal
                .request(method, json!({ "producerId": producer_id }))
                .await
                .map(|_| ());
            match &r {
                Ok(()) => log::info!("KOOK {method} 成功"),
                Err(e) => log::warn!("{method} 失败：{e}"),
            }
            let _ = done.send((paused, r.as_ref().copied().map_err(ToString::to_string)));
            if let Some(reply) = reply {
                let _ = reply.send(r);
            }
        }
    });
    tx
}

pub(super) fn own_say(method: &str, data: &Value, me: &str) -> Option<bool> {
    if method != "peerInfoChanged" && method != "peerPermissionChanged" {
        return None;
    }
    parse_peer_patch(data)
        .filter(|p| p.id == me)
        .and_then(|p| p.permission_say)
}

pub(super) struct MicRun<'a> {
    pub(super) mic: MicCtl,
    pub(super) prefs: &'a Prefs,
    pub(super) sink: &'a Sink,
    pub(super) producer: mpsc::UnboundedSender<ProducerOp>,
    pub(super) events: mpsc::UnboundedSender<CaptureEvent>,
    pub(super) uplink: AudioUplink,
    pub(super) epoch: u64,
    pub(super) device: Option<String>,
    pub(super) failed_at: Option<Instant>,
}

impl MicRun<'_> {
    pub(super) fn retry_due(&mut self, now: Instant) -> Option<Vec<MicAction>> {
        let due = self
            .failed_at
            .is_some_and(|t| now.saturating_duration_since(t) >= DEVICE_RETRY);
        if !due {
            return None;
        }
        self.failed_at = None;
        let retry = !self.mic.muted() && !self.mic.running();
        let actions = retry.then(|| self.mic.set_muted(false));
        log::info!(
            "KOOK 麦克风失败重试检查 retry={retry} muted={} running={} actions={actions:?}",
            self.mic.muted(),
            self.mic.running()
        );
        actions
    }

    pub(super) async fn apply(
        &mut self,
        actions: Vec<MicAction>,
        capture: &mut Option<Capture>,
        mut reply: Option<oneshot::Sender<AppResult<()>>>,
    ) {
        for a in actions {
            match a {
                MicAction::Start => {
                    if let Some(c) = capture.take() {
                        c.stop().await;
                    }
                    self.epoch += 1;
                    self.device = None;
                    let p = prefs_get(self.prefs);
                    log::info!(
                        "KOOK 启动麦克风采集 epoch={} source={:?} denoise={}({:?}) gain={}",
                        self.epoch,
                        p.source,
                        p.denoise.on(),
                        p.denoise.mode(),
                        p.gain.percent()
                    );
                    *capture = Some(Capture::start(
                        p.source,
                        p.gain,
                        p.denoise,
                        self.uplink.clone(),
                        p.talk,
                        self.epoch,
                        self.events.clone(),
                    ));
                }
                MicAction::Stop => {
                    if let Some(c) = capture.take() {
                        let dropped = c.stop().await;
                        log::info!("KOOK 停止麦克风采集 epoch={} dropped={dropped}", self.epoch);
                    }
                    self.device = None;
                }
                MicAction::Pause | MicAction::Resume => {
                    let pause = a == MicAction::Pause;
                    log::info!("KOOK 入队推流控制 pause={pause}");
                    let _ = self.producer.send((pause, reply.take()));
                }
                MicAction::Report(status, message) => {
                    let (device, message) = if status == MicStatus::Active {
                        self.device.clone_from(&message);
                        (message, None)
                    } else {
                        (self.device.clone(), message)
                    };
                    log::info!(
                        "KOOK 麦克风状态事件 status={status:?} muted={} device={device:?} message={message:?}",
                        self.mic.muted()
                    );
                    (self.sink)(VoiceEvent::Mic {
                        status,
                        muted: self.mic.muted(),
                        device,
                        message,
                    });
                }
            }
        }
        if let Some(r) = reply {
            let _ = r.send(Ok(()));
        }
    }

    pub(super) fn sync_prefs(&self) {
        if self.mic.muted()
            && let Ok(mut p) = self.prefs.lock()
        {
            p.muted = true;
        }
    }

    pub(super) fn on_capture(&mut self, ev: CaptureEvent) -> Vec<MicAction> {
        match ev {
            CaptureEvent::Started { epoch, device } if epoch == self.epoch => {
                self.failed_at = None;
                let actions = self.mic.on_started(Some(device.clone()));
                log::info!(
                    "KOOK 麦克风采集已启动 epoch={epoch} device={device} muted={} running={} actions={actions:?}",
                    self.mic.muted(),
                    self.mic.running()
                );
                actions
            }
            CaptureEvent::Failed {
                epoch,
                status,
                message,
            } if epoch == self.epoch => {
                self.failed_at = matches!(status, MicStatus::NoDevice | MicStatus::DeviceLost)
                    .then(Instant::now);
                let actions = self.mic.on_failed(status, message.clone());
                log::warn!(
                    "KOOK 麦克风采集失败 epoch={epoch} status={status:?} message={message} retry_armed={} muted={} running={} actions={actions:?}",
                    self.failed_at.is_some(),
                    self.mic.muted(),
                    self.mic.running()
                );
                actions
            }
            CaptureEvent::Level { epoch, level } if epoch == self.epoch && self.mic.running() => {
                (self.sink)(VoiceEvent::MicLevel { level });
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kook::voice::*;

    #[test]
    fn own_say_change_is_detected_only_for_me() {
        let d = json!({"peerId": "me", "permissionSay": false});
        assert_eq!(own_say("peerInfoChanged", &d, "me"), Some(false));
        assert_eq!(own_say("peerInfoChanged", &d, "u1"), None);
        assert_eq!(own_say("newPeer", &d, "me"), None);
        assert_eq!(
            own_say(
                "peerInfoChanged",
                &json!({"peerId": "me", "displayName": "x"}),
                "me"
            ),
            None
        );
    }
}
