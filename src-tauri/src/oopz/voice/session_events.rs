use std::time::Instant;

use super::connect::{make_remote_peer, now_ms, resolve_remote_uid, val_str};
use super::health::on_agora_connection_state;
use super::protocol::parse_data_stream_msg;
use super::session::{ConnectedSession, SPEAK_HOLD};
use crate::error::AppError;
use crate::oopz::cache::OopzVoiceBusEvent;
use crate::share::bridge::agora::VoiceEvent as AgoraEvent;
use crate::voice::health::{DownStats, UpStats, quality};
use crate::voice::{EndReason, Lost, Outcome, PeerPatch, VoiceEvent, health, prefs_get};

impl ConnectedSession<'_> {
    pub(super) fn on_lookup(&mut self, auid: u32, uid: String, name: String, avatar: String) {
        self.pending_lookups.remove(&auid);
        if let Ok(mut g) = self.uid_by_auid.lock() {
            g.insert(auid, uid.clone());
        }
        if let Ok(mut m) = self.mixer.lock() {
            m.ensure_pcm_track(auid, &uid);
        }
        if self.known_peers.insert(uid.clone()) {
            (self.sink)(VoiceEvent::PeerJoined {
                peer: make_remote_peer(uid, name, avatar),
            });
        }
    }

    pub(super) fn on_token_refresh(&mut self, res: Result<String, String>) -> Option<Outcome> {
        self.token_refreshing = false;
        match res {
            Ok(new_tok) => {
                if let Err(e) = self.voice.token(&new_tok) {
                    log::warn!("OOPZ 语音续期失败：{e}");
                }
                None
            }
            Err(e) => Some(Outcome::Lost(Lost {
                message: format!("OOPZ 语音令牌续期失败：{e}"),
                urgent: false,
                stable: self.connected_at.elapsed() >= health::STABLE_AFTER,
            })),
        }
    }

    fn on_agora_user_joined(&mut self, auid: u32) {
        let existing = self
            .uid_by_auid
            .lock()
            .ok()
            .and_then(|g| g.get(&auid).cloned());
        if let Some(uid) = existing {
            if let Ok(mut m) = self.mixer.lock() {
                m.ensure_pcm_track(auid, &uid);
            }
            if self.known_peers.insert(uid.clone()) {
                let p = self.ctx.cache.person(&uid);
                let name = p.as_ref().map_or_else(|| uid.clone(), |x| x.name.clone());
                let avatar = p.map(|x| x.avatar).unwrap_or_default();
                (self.sink)(VoiceEvent::PeerJoined {
                    peer: make_remote_peer(uid, name, avatar),
                });
            }
        } else if self.pending_lookups.insert(auid) {
            let c = self.ctx.clone();
            let tx = self.lookup_tx.clone();
            tauri::async_runtime::spawn(async move {
                let (uid, name, avatar) = resolve_remote_uid(&c, auid).await;
                let _ = tx.send((auid, uid, name, avatar));
            });
        }
    }

    fn request_token_refresh(&mut self) {
        self.token_refreshing = true;
        let c = self.ctx.clone();
        let tx = self.tok_tx.clone();
        let pw = prefs_get(self.prefs).password.unwrap_or_default();
        tauri::async_runtime::spawn(async move {
            let r = c
                .api
                .enter_channel("VOICE", &c.area_id, &c.channel_id, "", "", &pw, &c.self_pid)
                .await
                .and_then(|v| {
                    let t = val_str(v.get("supplierSign"));
                    if t.is_empty() {
                        Err(AppError::Format("续期令牌为空".into()))
                    } else {
                        Ok(t)
                    }
                })
                .map_err(|e| e.to_string());
            let _ = tx.send(r);
        });
    }

    pub(super) fn on_agora_event(&mut self, ev: AgoraEvent) -> Option<Outcome> {
        match ev {
            AgoraEvent::UserJoined(auid) => self.on_agora_user_joined(auid),
            AgoraEvent::UserOffline { uid: auid, .. } => {
                if let Ok(mut m) = self.mixer.lock() {
                    m.remove_track(auid);
                }
                let removed = self
                    .uid_by_auid
                    .lock()
                    .ok()
                    .and_then(|mut g| g.remove(&auid));
                if let Some(uid) = removed {
                    self.known_peers.remove(&uid);
                    self.speaking_until.remove(&uid);
                    (self.sink)(VoiceEvent::PeerLeft { id: uid });
                }
            }
            AgoraEvent::DataStream {
                uid: auid, data, ..
            } => {
                if let Some(ds) = parse_data_stream_msg(&data) {
                    let peer_id = if ds.uid.is_empty() {
                        self.resolve_peer_id(auid)
                    } else {
                        ds.uid
                    };
                    if !peer_id.is_empty() {
                        let mic_off = ds.m.map(|v| v != 0);
                        let headset_off = ds.hm.map(|v| v != 0);
                        log::info!(
                            "OOPZ 收到成员数据流 auid={auid} peer_id={peer_id} mic_off={mic_off:?} headset_off={headset_off:?}"
                        );
                        (self.sink)(VoiceEvent::PeerChanged {
                            patch: PeerPatch {
                                id: peer_id,
                                mic_off,
                                headset_off,
                                ..PeerPatch::default()
                            },
                        });
                    }
                }
            }
            AgoraEvent::Volume {
                uid: auid, volume, ..
            } => {
                if volume > 5 {
                    let peer_id = if auid == 0 {
                        self.ctx.self_uid.clone()
                    } else {
                        self.resolve_peer_id(auid)
                    };
                    self.speaking_until
                        .insert(peer_id, Instant::now() + SPEAK_HOLD);
                }
            }
            AgoraEvent::RtcStats {
                rtt_ms,
                tx_kbps,
                rx_kbps: _,
                tx_loss,
            } => {
                let loss = f64::from(tx_loss) / 100.0;
                let down = if let Ok(m) = self.mixer.lock() {
                    let (stats, depth) = m.stats();
                    DownStats::from_jitter(&stats, depth)
                } else {
                    DownStats::default()
                };
                (self.sink)(VoiceEvent::Link {
                    quality: quality(None, Some(loss)),
                    up: Some(UpStats {
                        score: 10u8.saturating_sub(tx_loss / 10),
                        loss,
                        packets: 0,
                        lost: 0,
                        bitrate: u64::from(tx_kbps),
                    }),
                    rtt: Some(rtt_ms),
                    down,
                });
            }
            AgoraEvent::TokenWillExpire | AgoraEvent::RequestToken if !self.token_refreshing => {
                self.request_token_refresh();
            }
            AgoraEvent::ConnectionState { state, reason } => {
                return on_agora_connection_state(
                    &mut self.health,
                    state,
                    reason,
                    self.connected_at,
                    Instant::now(),
                )
                .map(Outcome::Lost);
            }
            _ => {}
        }
        None
    }

    async fn on_voice_disabled(&mut self, area: String, disable_to: i64) {
        let next_disabled = disable_to > now_ms();
        log::info!(
            "OOPZ 收到禁麦控制事件 area={area} disable_to={disable_to} next_disabled={next_disabled} prev_disabled={}",
            self.server_disabled
        );
        if next_disabled != self.server_disabled {
            self.server_disabled = next_disabled;
            let acts = self.mic_ctl.set_say(!self.server_disabled);
            log::info!(
                "OOPZ MicCtl::set_say say={} mic_muted={} running={} actions={acts:?}",
                !self.server_disabled,
                self.mic_ctl.muted(),
                self.mic_ctl.running()
            );
            let _ = self.sync_mic_change(acts, "禁麦同步").await;
            let eff_mute = self.effective_mute();
            let ds_res = self.send_voice_state();
            log::info!(
                "OOPZ 禁麦状态同步完成 eff_mute={eff_mute} permission_say={} server_mute={} send_data={:?}",
                !self.server_disabled,
                self.server_disabled,
                ds_res.as_ref().err()
            );
            (self.sink)(VoiceEvent::PeerChanged {
                patch: PeerPatch {
                    id: self.ctx.self_uid.clone(),
                    mic_off: Some(eff_mute),
                    permission_say: Some(!self.server_disabled),
                    server_mute: Some(self.server_disabled),
                    ..PeerPatch::default()
                },
            });
        }
    }

    fn on_peer_state(&mut self, uid: String, joined: bool) {
        if joined {
            if let Some(p) = self.ctx.cache.person(&uid) {
                let cid = if p.common_id.is_empty() {
                    &p.pid
                } else {
                    &p.common_id
                };
                if let Ok(auid) = cid.parse::<u32>() {
                    if let Ok(mut g) = self.uid_by_auid.lock() {
                        g.insert(auid, uid.clone());
                    }
                    if let Ok(mut m) = self.mixer.lock() {
                        m.ensure_pcm_track(auid, &uid);
                    }
                }
                if self.known_peers.insert(uid.clone()) {
                    (self.sink)(VoiceEvent::PeerJoined {
                        peer: make_remote_peer(uid, p.name, p.avatar),
                    });
                }
            }
        } else if self.known_peers.remove(&uid) {
            self.speaking_until.remove(&uid);
            if let Ok(mut m) = self.mixer.lock() {
                m.remove_peer(&uid);
            }
            (self.sink)(VoiceEvent::PeerLeft { id: uid });
        }
    }

    pub(super) async fn on_bus_event(&mut self, ev: OopzVoiceBusEvent) -> Option<Outcome> {
        match ev {
            OopzVoiceBusEvent::VoiceDisabled { area, disable_to } if area == self.ctx.area_id => {
                self.on_voice_disabled(area, disable_to).await;
            }
            OopzVoiceBusEvent::Kicked { area, channel }
                if channel == self.ctx.channel_id
                    && (area.is_empty() || area == self.ctx.area_id) =>
            {
                log::info!("OOPZ 收到踢出语音频道事件 area={area} channel={channel}");
                return Some(Outcome::End(
                    EndReason::Kicked,
                    Some("已被移出语音频道".into()),
                ));
            }
            OopzVoiceBusEvent::Moved { area, to }
                if area == self.ctx.area_id && to != self.ctx.channel_id =>
            {
                log::info!("OOPZ 收到移动语音频道事件 area={area} to={to}");
                return Some(Outcome::End(EndReason::Replaced, None));
            }
            OopzVoiceBusEvent::PeerState {
                area,
                channel,
                uid,
                joined,
            } if area == self.ctx.area_id
                && channel == self.ctx.channel_id
                && uid != self.ctx.self_uid =>
            {
                log::info!(
                    "OOPZ 收到成员语音频道事件 area={area} channel={channel} uid={uid} joined={joined}"
                );
                self.on_peer_state(uid, joined);
            }
            _ => {}
        }
        None
    }
}
