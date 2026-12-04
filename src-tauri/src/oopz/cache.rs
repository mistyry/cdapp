use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use tokio::sync::{broadcast, mpsc};

use crate::platform::types::{Asset, Channel, ChannelKind};

const MAX_MESSAGE_CACHE: usize = 4096;
const MAX_UPLOAD_CACHE: usize = 256;

#[derive(Debug, Clone)]
pub(crate) struct CachedMessage {
    pub(crate) area_id: String,
    pub(crate) channel_id: String,
    pub(crate) raw_timestamp: String,
    pub(crate) person: String,
    pub(crate) is_dm: bool,
    pub(crate) target_uid: String,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CachedPerson {
    pub(crate) uid: String,
    pub(crate) pid: String,
    pub(crate) common_id: String,
    pub(crate) name: String,
    pub(crate) avatar: String,
    pub(crate) bot: bool,
    pub(crate) system: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CachedSticker {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) url: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OopzSubscriptionItem {
    pub(crate) id: String,
    pub(crate) group_id: String,
    pub(crate) group_name: String,
    pub(crate) item_type: String,
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone)]
pub(crate) enum OopzVoiceBusEvent {
    VoiceDisabled {
        area: String,
        disable_to: i64,
    },
    Kicked {
        area: String,
        channel: String,
    },
    Moved {
        area: String,
        to: String,
    },
    PeerState {
        area: String,
        channel: String,
        uid: String,
        joined: bool,
    },
}

#[derive(Debug, Clone)]
pub(crate) enum GatewaySubCmd {
    Areas(Vec<String>),
    VoiceChannels(Vec<String>),
}

#[derive(Default)]
struct Inner {
    areas: Vec<String>,
    subscriptions: Vec<OopzSubscriptionItem>,
    channel_area: HashMap<String, String>,
    channel_kind: HashMap<String, ChannelKind>,
    voice_channels: HashMap<String, Vec<String>>,
    voice_user_channel: HashMap<String, (String, String)>,
    live_audience_limit: HashMap<(String, String), u32>,
    live_limit_epoch: u64,
    live_limit_seq: u64,
    #[cfg_attr(not(windows), allow(dead_code))]
    live_limit_ver: HashMap<(String, String), u64>,
    messages: HashMap<String, CachedMessage>,
    message_order: VecDeque<String>,
    dm_targets: HashMap<String, String>,
    persons: HashMap<String, CachedPerson>,
    #[cfg_attr(not(windows), allow(dead_code))]
    common_to_uid: HashMap<String, String>,
    uploads: HashMap<String, Asset>,
    upload_order: VecDeque<String>,
    official_stickers: HashMap<String, CachedSticker>,
    official_stickers_loaded: bool,
    area_roles: HashMap<String, HashMap<i64, String>>,
    system_groups: HashMap<String, String>,
    gw_sub: Option<mpsc::UnboundedSender<GatewaySubCmd>>,
}

impl Inner {
    fn bump_live_limit_key(&mut self, key: (String, String)) -> u64 {
        self.live_limit_seq = self.live_limit_seq.wrapping_add(1);
        if self.live_limit_seq == 0 {
            self.live_limit_seq = 1;
            self.live_limit_epoch = self.live_limit_epoch.wrapping_add(1);
            self.live_limit_ver.clear();
        }
        let seq = self.live_limit_seq;
        self.live_limit_ver.insert(key, seq);
        seq
    }

    fn merge_person_locked(&mut self, incoming: CachedPerson, overwrite_non_empty: bool) {
        if incoming.uid.is_empty() {
            return;
        }
        if let Some(existing) = self.persons.get_mut(&incoming.uid) {
            let take = |dst: &mut String, src: String| {
                if !src.is_empty() && (overwrite_non_empty || dst.is_empty()) {
                    *dst = src;
                    true
                } else {
                    false
                }
            };
            take(&mut existing.name, incoming.name);
            take(&mut existing.avatar, incoming.avatar);
            let idx_pid = take(&mut existing.pid, incoming.pid).then(|| existing.pid.clone());
            let idx_common = take(&mut existing.common_id, incoming.common_id)
                .then(|| existing.common_id.clone());
            existing.bot |= incoming.bot;
            existing.system |= incoming.system;
            if let Some(cid) = idx_common {
                self.common_to_uid.insert(cid, incoming.uid.clone());
            }
            if let Some(pid) = idx_pid {
                self.common_to_uid.insert(pid, incoming.uid);
            }
            return;
        }
        if !overwrite_non_empty && incoming.name.is_empty() {
            return;
        }
        if !incoming.common_id.is_empty() {
            self.common_to_uid
                .insert(incoming.common_id.clone(), incoming.uid.clone());
        }
        if !incoming.pid.is_empty() {
            self.common_to_uid
                .insert(incoming.pid.clone(), incoming.uid.clone());
        }
        self.persons.insert(incoming.uid.clone(), incoming);
    }
}

#[derive(Clone)]
pub(crate) struct OopzCache {
    inner: Arc<Mutex<Inner>>,
    bus: broadcast::Sender<OopzVoiceBusEvent>,
}

impl Default for OopzCache {
    fn default() -> Self {
        let (bus, _) = broadcast::channel(128);
        Self {
            inner: Arc::new(Mutex::new(Inner::default())),
            bus,
        }
    }
}

impl OopzCache {
    pub(crate) fn clear(&self) {
        if let Ok(mut g) = self.inner.lock() {
            let live_limit_epoch = g.live_limit_epoch.wrapping_add(1);
            *g = Inner {
                live_limit_epoch,
                ..Inner::default()
            };
        }
    }

    #[cfg(windows)]
    pub(crate) fn subscribe_voice_bus(&self) -> broadcast::Receiver<OopzVoiceBusEvent> {
        self.bus.subscribe()
    }

    pub(crate) fn emit_voice_bus(&self, ev: OopzVoiceBusEvent) {
        let _ = self.bus.send(ev);
    }

    pub(crate) fn set_gw_sub(&self, tx: Option<mpsc::UnboundedSender<GatewaySubCmd>>) {
        if let Ok(mut g) = self.inner.lock() {
            g.gw_sub = tx;
        }
    }

    pub(crate) fn set_areas(&self, areas: Vec<String>) {
        if let Ok(mut g) = self.inner.lock() {
            g.areas.clone_from(&areas);
            if let Some(tx) = &g.gw_sub {
                let _ = tx.send(GatewaySubCmd::Areas(areas));
            }
        }
    }

    #[must_use]
    pub(crate) fn areas(&self) -> Vec<String> {
        self.inner
            .lock()
            .map(|g| g.areas.clone())
            .unwrap_or_default()
    }

    pub(crate) fn set_subscriptions(&self, items: Vec<OopzSubscriptionItem>) {
        if let Ok(mut g) = self.inner.lock() {
            g.subscriptions = items;
        }
    }

    #[must_use]
    pub(crate) fn subscriptions(&self) -> Vec<OopzSubscriptionItem> {
        self.inner
            .lock()
            .map(|g| g.subscriptions.clone())
            .unwrap_or_default()
    }

    pub(crate) fn rename_group(&self, group_id: &str, name: &str) {
        if group_id.is_empty() {
            return;
        }
        if let Ok(mut g) = self.inner.lock() {
            for item in &mut g.subscriptions {
                if item.group_id == group_id {
                    name.clone_into(&mut item.group_name);
                }
            }
        }
    }

    pub(crate) fn record_channels(&self, area_id: &str, list: &[Channel], members_synced: bool) {
        if let Ok(mut g) = self.inner.lock() {
            let current_ids: HashSet<&str> = list.iter().map(|ch| ch.id.as_str()).collect();
            let stale_ids: Vec<String> = g
                .channel_area
                .iter()
                .filter(|(cid, area)| {
                    area.as_str() == area_id && !current_ids.contains(cid.as_str())
                })
                .map(|(cid, _)| cid.clone())
                .collect();
            for cid in &stale_ids {
                g.channel_area.remove(cid);
                g.channel_kind.remove(cid);
            }
            if !stale_ids.is_empty() {
                g.voice_user_channel
                    .retain(|_, (_, cid)| !stale_ids.iter().any(|old| old == cid));
                g.live_audience_limit
                    .retain(|(cid, _), _| !stale_ids.iter().any(|old| old == cid));
                g.live_limit_ver
                    .retain(|(cid, _), _| !stale_ids.iter().any(|old| old == cid));
            }
            let mut voice_ids = Vec::new();
            for ch in list {
                g.channel_area.insert(ch.id.clone(), area_id.to_owned());
                g.channel_kind.insert(ch.id.clone(), ch.kind);
                if ch.kind == ChannelKind::Voice {
                    voice_ids.push(ch.id.clone());
                    if members_synced || !ch.users.is_empty() {
                        let live_uids: HashSet<&str> = ch
                            .users
                            .iter()
                            .filter(|u| u.live.is_some())
                            .map(|u| u.id.as_str())
                            .collect();
                        g.live_audience_limit.retain(|(cid, uid), _| {
                            cid != &ch.id || live_uids.contains(uid.as_str())
                        });
                        g.live_limit_ver.retain(|(cid, uid), _| {
                            cid != &ch.id || live_uids.contains(uid.as_str())
                        });
                    }
                    for u in &ch.users {
                        g.voice_user_channel
                            .insert(u.id.clone(), (area_id.to_owned(), ch.id.clone()));
                        if let Some(limit) =
                            u.live.as_ref().map(|l| l.audience_limit).filter(|&l| l > 0)
                        {
                            let key = (ch.id.clone(), u.id.clone());
                            g.live_audience_limit.insert(key.clone(), limit);
                            g.bump_live_limit_key(key);
                        }
                        if !u.id.is_empty() && (!u.common_id.is_empty() || !u.pid.is_empty()) {
                            let name = if u.nickname.is_empty() {
                                u.username.clone()
                            } else {
                                u.nickname.clone()
                            };
                            g.merge_person_locked(
                                CachedPerson {
                                    uid: u.id.clone(),
                                    pid: u.pid.clone(),
                                    common_id: u.common_id.clone(),
                                    name,
                                    avatar: u.avatar.clone(),
                                    bot: false,
                                    system: false,
                                },
                                true,
                            );
                        }
                    }
                }
            }
            g.voice_channels.insert(area_id.to_owned(), voice_ids);
            let all_voice: Vec<String> = g.voice_channels.values().flatten().cloned().collect();
            if let Some(tx) = &g.gw_sub {
                let _ = tx.send(GatewaySubCmd::VoiceChannels(all_voice));
            }
        }
    }

    #[must_use]
    pub(crate) fn voice_channels(&self) -> Vec<String> {
        self.inner
            .lock()
            .map(|g| g.voice_channels.values().flatten().cloned().collect())
            .unwrap_or_default()
    }

    #[must_use]
    pub(crate) fn area_of_channel(&self, channel_id: &str) -> Option<String> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.channel_area.get(channel_id).cloned())
    }

    #[must_use]
    pub(crate) fn is_voice_channel(&self, channel_id: &str) -> bool {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.channel_kind.get(channel_id).copied())
            == Some(ChannelKind::Voice)
    }

    pub(crate) fn set_voice_member(
        &self,
        area_id: &str,
        channel_id: &str,
        uid: &str,
        joined: bool,
    ) {
        if let Ok(mut g) = self.inner.lock() {
            if joined {
                g.voice_user_channel
                    .insert(uid.to_owned(), (area_id.to_owned(), channel_id.to_owned()));
            } else if g
                .voice_user_channel
                .get(uid)
                .is_some_and(|(_, cid)| cid == channel_id)
            {
                g.voice_user_channel.remove(uid);
            }
            if !joined {
                let key = (channel_id.to_owned(), uid.to_owned());
                g.live_audience_limit.remove(&key);
                g.live_limit_ver.remove(&key);
            }
        }
    }

    pub(crate) fn set_live_audience_limit(&self, channel_id: &str, uid: &str, limit: u32) {
        if channel_id.is_empty() || uid.is_empty() {
            return;
        }
        if let Ok(mut g) = self.inner.lock() {
            let key = (channel_id.to_owned(), uid.to_owned());
            if limit > 0 {
                g.live_audience_limit.insert(key.clone(), limit);
                g.bump_live_limit_key(key);
            } else {
                g.live_audience_limit.remove(&key);
                g.live_limit_ver.remove(&key);
            }
        }
    }

    #[cfg(windows)]
    #[must_use]
    pub(crate) fn bump_live_audience_limit_version(
        &self,
        channel_id: &str,
        uid: &str,
    ) -> (u64, u64) {
        if channel_id.is_empty() || uid.is_empty() {
            return (0, 0);
        }
        if let Ok(mut g) = self.inner.lock() {
            let ver = g.bump_live_limit_key((channel_id.to_owned(), uid.to_owned()));
            return (g.live_limit_epoch, ver);
        }
        (0, 0)
    }

    #[cfg(windows)]
    pub(crate) fn set_live_audience_limit_if_version(
        &self,
        channel_id: &str,
        uid: &str,
        limit: u32,
        expected: (u64, u64),
    ) -> bool {
        if channel_id.is_empty() || uid.is_empty() || expected.1 == 0 {
            return false;
        }
        if let Ok(mut g) = self.inner.lock() {
            let key = (channel_id.to_owned(), uid.to_owned());
            if g.live_limit_epoch != expected.0
                || g.live_limit_ver.get(&key).copied().unwrap_or(0) != expected.1
            {
                return false;
            }
            if limit > 0 {
                g.live_audience_limit.insert(key.clone(), limit);
                g.bump_live_limit_key(key);
            } else {
                g.live_audience_limit.remove(&key);
                g.live_limit_ver.remove(&key);
            }
            return true;
        }
        false
    }

    #[cfg(windows)]
    #[must_use]
    pub(crate) fn live_audience_limit(&self, channel_id: &str, uid: &str) -> u32 {
        self.inner
            .lock()
            .ok()
            .and_then(|g| {
                g.live_audience_limit
                    .get(&(channel_id.to_owned(), uid.to_owned()))
                    .copied()
            })
            .unwrap_or(0)
    }

    #[must_use]
    pub(crate) fn voice_location(&self, uid: &str) -> Option<(String, String)> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.voice_user_channel.get(uid).cloned())
    }

    pub(crate) fn remember_message(&self, msg_id: &str, meta: CachedMessage) {
        if msg_id.is_empty() {
            return;
        }
        if let Ok(mut g) = self.inner.lock() {
            if !g.messages.contains_key(msg_id) {
                if g.message_order.len() >= MAX_MESSAGE_CACHE
                    && let Some(old) = g.message_order.pop_front()
                {
                    g.messages.remove(&old);
                }
                g.message_order.push_back(msg_id.to_owned());
            }
            g.messages.insert(msg_id.to_owned(), meta);
        }
    }

    #[must_use]
    pub(crate) fn message_meta(&self, msg_id: &str) -> Option<CachedMessage> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.messages.get(msg_id).cloned())
    }

    pub(crate) fn remember_dm_target(&self, session_id: &str, peer_uid: &str) {
        if !session_id.is_empty()
            && !peer_uid.is_empty()
            && let Ok(mut g) = self.inner.lock()
        {
            g.dm_targets
                .insert(session_id.to_owned(), peer_uid.to_owned());
        }
    }

    #[must_use]
    pub(crate) fn dm_target(&self, session_id: &str) -> Option<String> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.dm_targets.get(session_id).cloned())
    }

    #[must_use]
    pub(crate) fn owns_dm(&self, session_id: &str) -> bool {
        self.dm_target(session_id).is_some()
    }

    pub(crate) fn remember_person(&self, p: CachedPerson) {
        if let Ok(mut g) = self.inner.lock() {
            g.merge_person_locked(p, true);
        }
    }

    pub(crate) fn remember_person_missing(&self, p: CachedPerson) {
        if let Ok(mut g) = self.inner.lock() {
            g.merge_person_locked(p, false);
        }
    }

    #[must_use]
    pub(crate) fn person(&self, uid: &str) -> Option<CachedPerson> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.persons.get(uid).cloned())
    }

    #[cfg(windows)]
    #[must_use]
    pub(crate) fn uid_for_common(&self, cid: &str) -> Option<String> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.common_to_uid.get(cid).cloned())
    }

    pub(crate) fn remember_upload(&self, asset: Asset) {
        if asset.url.is_empty() {
            return;
        }
        if let Ok(mut g) = self.inner.lock() {
            if !g.uploads.contains_key(&asset.url) {
                if g.upload_order.len() >= MAX_UPLOAD_CACHE
                    && let Some(old) = g.upload_order.pop_front()
                {
                    g.uploads.remove(&old);
                }
                g.upload_order.push_back(asset.url.clone());
            }
            g.uploads.insert(asset.url.clone(), asset);
        }
    }

    #[must_use]
    pub(crate) fn upload_by_url(&self, url: &str) -> Option<Asset> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.uploads.get(url).cloned())
    }

    #[must_use]
    pub(crate) fn official_stickers_loaded(&self) -> bool {
        self.inner.lock().is_ok_and(|g| g.official_stickers_loaded)
    }

    pub(crate) fn set_official_stickers(&self, list: Vec<CachedSticker>) {
        if let Ok(mut g) = self.inner.lock() {
            let mut added = 0usize;
            for item in list {
                if !item.id.is_empty() && item.url.starts_with("https://") {
                    g.official_stickers.insert(item.id.clone(), item);
                    added += 1;
                }
            }
            if added > 0 {
                g.official_stickers_loaded = true;
            }
        }
    }

    #[must_use]
    pub(crate) fn official_sticker(&self, id: &str) -> Option<CachedSticker> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.official_stickers.get(id).cloned())
    }

    pub(crate) fn set_area_roles(&self, area_id: &str, roles: &[(i64, String)]) {
        if area_id.is_empty() {
            return;
        }
        if let Ok(mut g) = self.inner.lock() {
            let map = roles
                .iter()
                .filter(|(id, name)| *id > 0 && !name.is_empty())
                .map(|(id, name)| (*id, name.clone()))
                .collect();
            g.area_roles.insert(area_id.to_owned(), map);
        }
    }

    #[must_use]
    pub(crate) fn area_role_name(&self, area_id: &str, role_id: i64) -> Option<String> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.area_roles.get(area_id)?.get(&role_id).cloned())
    }

    pub(crate) fn set_system_group(&self, area: &str, group_id: &str) {
        if area.is_empty() || group_id.is_empty() {
            return;
        }
        if let Ok(mut g) = self.inner.lock() {
            g.system_groups.insert(area.to_owned(), group_id.to_owned());
        }
    }

    #[must_use]
    pub(crate) fn system_group(&self, area: &str) -> Option<String> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.system_groups.get(area).cloned())
    }

    pub(crate) fn record_channel_meta(&self, area: &str, channel_id: &str, kind: ChannelKind) {
        if area.is_empty() || channel_id.is_empty() {
            return;
        }
        if let Ok(mut g) = self.inner.lock() {
            g.channel_area
                .insert(channel_id.to_owned(), area.to_owned());
            g.channel_kind.insert(channel_id.to_owned(), kind);
        }
    }

    pub(crate) fn remove_channel(&self, channel_id: &str) {
        if channel_id.is_empty() {
            return;
        }
        if let Ok(mut g) = self.inner.lock() {
            g.channel_area.remove(channel_id);
            g.channel_kind.remove(channel_id);
            g.voice_user_channel.retain(|_, (_, cid)| cid != channel_id);
            g.live_audience_limit
                .retain(|(cid, _), _| cid != channel_id);
            g.live_limit_ver.retain(|(cid, _), _| cid != channel_id);
            let mut voice_changed = false;
            for list in g.voice_channels.values_mut() {
                let before = list.len();
                list.retain(|cid| cid != channel_id);
                if list.len() != before {
                    voice_changed = true;
                }
            }
            if voice_changed {
                let all_voice: Vec<String> = g.voice_channels.values().flatten().cloned().collect();
                if let Some(tx) = &g.gw_sub {
                    let _ = tx.send(GatewaySubCmd::VoiceChannels(all_voice));
                }
            }
        }
    }
}
