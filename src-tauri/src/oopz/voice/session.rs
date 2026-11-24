use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use tokio::sync::{broadcast, mpsc};

use super::OopzVoiceContext;
use super::connect::{UidByAuid, exit_room, sync_mixer_prefs, voice_native};
use super::ctl::should_exit_room;
use super::health::check_voice_health;
use super::lane::{VOICE_RETIRE_TIMEOUT, teardown_resources};
use super::mic::{WinMicHooks, drive_mic_actions, mic_retry_due, sync_muted_prefs};
use super::protocol::encode_data_stream_msg;
use crate::audio::capture::{Capture, CaptureEvent};
use crate::audio::mic::{MicAction, MicCtl};
use crate::audio::mixer::{Mixer, Throttle};
use crate::audio::output::{OutputEvent, Playback};
use crate::oopz::cache::OopzVoiceBusEvent;
use crate::share::bridge::BridgeError;
use crate::share::bridge::agora::{Voice as AgoraVoice, VoiceEvent as AgoraEvent};
use crate::voice::{
    Ctl, EndReason, Lost, Outcome, Peer, Phase, Prefs, Sink, VoiceEvent, health, output_event,
    prefs_get,
};

const HEALTH_TICK: Duration = Duration::from_secs(2);
const DEVICE_RETRY_TICK: Duration = Duration::from_secs(2);
const SPEAK_EVERY: Duration = Duration::from_millis(200);
pub(super) const SPEAK_HOLD: Duration = Duration::from_millis(450);

pub(super) struct ConnectedInit {
    pub(super) voice: AgoraVoice,
    pub(super) mixer: Arc<Mutex<Mixer>>,
    pub(super) uid_by_auid: UidByAuid,
    pub(super) initial_peers: Vec<Peer>,
    pub(super) server_disabled: bool,
    pub(super) agora_rx: mpsc::UnboundedReceiver<AgoraEvent>,
    pub(super) bus_rx: broadcast::Receiver<OopzVoiceBusEvent>,
}

struct SessionRx {
    cap: mpsc::UnboundedReceiver<CaptureEvent>,
    out: mpsc::UnboundedReceiver<OutputEvent>,
    lookup: mpsc::UnboundedReceiver<(u32, String, String, String)>,
    tok: mpsc::UnboundedReceiver<Result<String, String>>,
    agora: mpsc::UnboundedReceiver<AgoraEvent>,
    bus: broadcast::Receiver<OopzVoiceBusEvent>,
}

pub(super) struct ConnectedSession<'a> {
    pub(super) ctx: &'a OopzVoiceContext,
    pub(super) prefs: &'a Prefs,
    pub(super) sink: &'a Sink,
    pub(super) pid_num: u64,
    pub(super) voice: AgoraVoice,
    pub(super) mixer: Arc<Mutex<Mixer>>,
    pub(super) uid_by_auid: UidByAuid,
    pub(super) mic_ctl: MicCtl,
    pub(super) deafened: bool,
    pub(super) server_disabled: bool,
    pub(super) cap_tx: mpsc::UnboundedSender<CaptureEvent>,
    pub(super) out_tx: mpsc::UnboundedSender<OutputEvent>,
    pub(super) cap_epoch: u64,
    pub(super) out_epoch: u64,
    pub(super) mic_device: Option<String>,
    pub(super) failed_at: Option<Instant>,
    pub(super) capture: Option<Capture>,
    pub(super) playback: Option<Playback>,
    pub(super) connected_at: Instant,
    pub(super) health: health::Health,
    pub(super) known_peers: HashSet<String>,
    pub(super) speaking_until: HashMap<String, Instant>,
    pub(super) speak_throttle: Throttle,
    pub(super) lookup_tx: mpsc::UnboundedSender<(u32, String, String, String)>,
    pub(super) pending_lookups: HashSet<u32>,
    pub(super) token_refreshing: bool,
    pub(super) tok_tx: mpsc::UnboundedSender<Result<String, String>>,
}

impl<'a> ConnectedSession<'a> {
    pub(super) fn effective_mute(&self) -> bool {
        self.mic_ctl.muted() || self.server_disabled
    }

    pub(super) fn send_voice_state(&self) -> Result<(), BridgeError> {
        let ds = encode_data_stream_msg(
            &self.ctx.self_uid,
            self.pid_num,
            self.effective_mute(),
            self.deafened,
        );
        self.voice.send_data(&ds)
    }

    pub(super) fn ensure_playback(&mut self) {
        if self.playback.is_none() {
            self.out_epoch += 1;
            self.playback = Some(Playback::start(
                prefs_get(self.prefs).output,
                self.mixer.clone(),
                self.out_epoch,
                self.out_tx.clone(),
            ));
        }
    }

    pub(super) async fn apply_mic(&mut self, actions: Vec<MicAction>) -> (Option<String>, bool) {
        let mut hooks = WinMicHooks {
            voice: &mut self.voice,
            prefs: self.prefs,
            cap_tx: &self.cap_tx,
            cap_epoch: &mut self.cap_epoch,
            mic_device: &mut self.mic_device,
            capture: &mut self.capture,
            sink: self.sink,
        };
        drive_mic_actions(actions, &mut self.mic_ctl, self.server_disabled, &mut hooks).await
    }

    pub(super) async fn sync_mic_change(
        &mut self,
        actions: Vec<MicAction>,
        err_ctx: &str,
    ) -> Option<String> {
        let (mut err, synced_mute) = self.apply_mic(actions).await;
        sync_muted_prefs(self.prefs, &self.mic_ctl);
        let eff_mute = self.effective_mute();
        if !synced_mute && let Err(e) = self.voice.set_mic_mute(eff_mute) {
            let msg = e.to_string();
            log::warn!("OOPZ {err_ctx} set_mic_mute({eff_mute}) 失败：{msg}");
            if err.is_none() {
                err = Some(msg);
            }
        }
        err
    }

    pub(super) fn resolve_peer_id(&self, auid: u32) -> String {
        self.uid_by_auid
            .lock()
            .ok()
            .and_then(|g| g.get(&auid).cloned())
            .unwrap_or_else(|| auid.to_string())
    }

    fn on_speak_tick(&mut self) {
        let now = Instant::now();
        self.speaking_until.retain(|_, until| *until > now);
        let mut ids: Vec<String> = self.speaking_until.keys().cloned().collect();
        if let Ok(m) = self.mixer.lock() {
            for p in m.speaking() {
                if !ids.contains(&p) {
                    ids.push(p);
                }
            }
        }
        ids.sort();
        if let Some(changed) = self.speak_throttle.update(now, ids) {
            (self.sink)(VoiceEvent::Speaking { ids: changed });
        }
    }

    async fn on_retry_tick(&mut self) {
        let Some(acts) = mic_retry_due(
            &mut self.mic_ctl,
            &mut self.failed_at,
            self.server_disabled,
            Instant::now(),
        ) else {
            return;
        };
        log::info!(
            "OOPZ 麦克风失败自动重试 server_disabled={} muted={} running={} actions={acts:?}",
            self.server_disabled,
            self.mic_ctl.muted(),
            self.mic_ctl.running()
        );
        let _ = self.apply_mic(acts).await;
        sync_muted_prefs(self.prefs, &self.mic_ctl);
    }

    async fn start(
        ctx: &'a OopzVoiceContext,
        init: ConnectedInit,
        sink: &'a Sink,
        prefs: &'a Prefs,
    ) -> (Self, SessionRx) {
        let initial_prefs = prefs_get(prefs);
        sync_mixer_prefs(&init.mixer, &initial_prefs);
        let mic_ctl = MicCtl::new(initial_prefs.muted);
        let deafened = initial_prefs.deafen.on();
        let pid_num = ctx.self_pid.parse::<u64>().unwrap_or(0);
        let (cap_tx, cap_rx) = mpsc::unbounded_channel();
        let (out_tx, out_rx) = mpsc::unbounded_channel();
        let (lookup_tx, lookup_rx) = mpsc::unbounded_channel();
        let (tok_tx, tok_rx) = mpsc::unbounded_channel();
        let connected_at = Instant::now();
        let mut health = health::Health::default();
        health.check(connected_at, SystemTime::now());
        let known_peers: HashSet<String> =
            init.initial_peers.iter().map(|p| p.id.clone()).collect();

        let mut session = Self {
            ctx,
            prefs,
            sink,
            pid_num,
            voice: init.voice,
            mixer: init.mixer,
            uid_by_auid: init.uid_by_auid,
            mic_ctl,
            deafened,
            server_disabled: init.server_disabled,
            cap_tx,
            out_tx,
            cap_epoch: 0,
            out_epoch: 0,
            mic_device: None,
            failed_at: None,
            capture: None,
            playback: None,
            connected_at,
            health,
            known_peers,
            speaking_until: HashMap::new(),
            speak_throttle: Throttle::new(SPEAK_EVERY),
            lookup_tx,
            pending_lookups: HashSet::new(),
            token_refreshing: false,
            tok_tx,
        };
        session.emit_initial_connected(&init.initial_peers);
        let actions = session
            .mic_ctl
            .on_connected(!session.server_disabled, false);
        log::info!(
            "OOPZ MicCtl::on_connected say={} muted={} running={} actions={actions:?}",
            !session.server_disabled,
            session.mic_ctl.muted(),
            session.mic_ctl.running()
        );
        let _ = session.apply_mic(actions).await;
        if session.deafened {
            sink(output_event(true, false, None, None));
        } else {
            session.ensure_playback();
        }
        let rx = SessionRx {
            cap: cap_rx,
            out: out_rx,
            lookup: lookup_rx,
            tok: tok_rx,
            agora: init.agora_rx,
            bus: init.bus_rx,
        };
        (session, rx)
    }

    fn emit_initial_connected(&self, initial_peers: &[Peer]) {
        let eff_mute = self.effective_mute();
        let mute_rc = self.voice.set_mic_mute(eff_mute);
        let deaf_rc = self.voice.set_deafen(self.deafened);
        let ds_rc = self.send_voice_state();
        log::info!(
            "OOPZ 初始媒体状态 effective_mute={eff_mute} mic_muted={} server_disabled={} deafened={} set_mic_mute={:?} set_deafen={:?} send_data={:?}",
            self.mic_ctl.muted(),
            self.server_disabled,
            self.deafened,
            mute_rc.as_ref().err(),
            deaf_rc.as_ref().err(),
            ds_rc.as_ref().err()
        );
        let me_peer = Peer {
            id: self.ctx.self_uid.clone(),
            name: self.ctx.self_name.clone(),
            avatar: self.ctx.self_avatar.clone(),
            device: "oopz".into(),
            mic_off: eff_mute,
            headset_off: self.deafened,
            permission_say: !self.server_disabled,
            server_mute: self.server_disabled,
            server_deafen: false,
            join_voice: None,
        };
        (self.sink)(VoiceEvent::state(Phase::Connected, None, None));
        (self.sink)(VoiceEvent::Joined {
            me: me_peer,
            peers: initial_peers.to_vec(),
        });
    }

    async fn teardown(mut self, ctx: &OopzVoiceContext, exit: bool) {
        let _ = self.mic_ctl.on_disconnected();
        let capture = self.capture.take();
        let playback = self.playback.take();
        let voice = self.voice;
        teardown_resources(
            voice_native().retire_wait(voice, VOICE_RETIRE_TIMEOUT),
            capture,
            playback,
            async {
                if exit {
                    exit_room(ctx).await;
                }
            },
        )
        .await;
        if let Ok(mut m) = self.mixer.lock() {
            m.reset();
        }
        if !self.speak_throttle.is_idle() {
            (self.sink)(VoiceEvent::Speaking { ids: Vec::new() });
        }
    }
}

pub(super) async fn run_connected(
    ctx: &OopzVoiceContext,
    init: ConnectedInit,
    ctl: &mut mpsc::UnboundedReceiver<Ctl>,
    sink: &Sink,
    prefs: &Prefs,
) -> Outcome {
    let (mut session, mut rx) = ConnectedSession::start(ctx, init, sink, prefs).await;
    let mut health_tick = tokio::time::interval(HEALTH_TICK);
    health_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut speak_tick = tokio::time::interval(Duration::from_millis(120));
    let mut retry_tick = tokio::time::interval(DEVICE_RETRY_TICK);
    retry_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    let outcome = loop {
        tokio::select! {
            _ = health_tick.tick() => {
                if let Some(lost) = check_voice_health(&mut session.health, session.connected_at, Instant::now(), SystemTime::now()) {
                    break Outcome::Lost(lost);
                }
            }
            _ = retry_tick.tick() => session.on_retry_tick().await,
            _ = speak_tick.tick() => session.on_speak_tick(),
            c = ctl.recv() => match c {
                Some(c) => if let Some(out) = session.on_ctl(c).await {
                    break out;
                },
                None => break Outcome::End(EndReason::Left, None),
            },
            Some(ev) = rx.cap.recv() => session.on_capture_event(ev).await,
            Some(ev) = rx.out.recv() => session.on_output_event(ev),
            Some((auid, uid, name, avatar)) = rx.lookup.recv() => session.on_lookup(auid, uid, name, avatar),
            Some(res) = rx.tok.recv() => if let Some(out) = session.on_token_refresh(res) {
                break out;
            },
            ev = rx.agora.recv() => match ev {
                Some(ev) => if let Some(out) = session.on_agora_event(ev) {
                    break out;
                },
                None => break Outcome::Lost(Lost {
                    message: "Agora 事件通道断开".into(),
                    urgent: false,
                    stable: session.connected_at.elapsed() >= health::STABLE_AFTER,
                }),
            },
            ev = rx.bus.recv() => if let Ok(ev) = ev
                && let Some(out) = session.on_bus_event(ev).await
            {
                break out;
            },
        }
    };

    let exit = should_exit_room(&outcome);
    session.teardown(ctx, exit).await;
    outcome
}
