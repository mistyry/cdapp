#[cfg(windows)]
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
#[cfg(windows)]
use tokio::sync::mpsc;

#[cfg(windows)]
use super::signaling::{ShareSignaling, ViewerInfo};

pub const OOPZ_MSG_JOIN: u8 = 1;
pub const OOPZ_MSG_UPDATE: u8 = 3;
pub const OOPZ_MSG_LEAVE: u8 = 4;
pub const OOPZ_BROADCAST_INTERVAL: Duration = Duration::from_secs(1);
pub const OOPZ_JOIN_RETRY_INTERVAL: Duration = Duration::from_millis(300);
pub const OOPZ_JOIN_MAX_ATTEMPTS: u8 = 10;
pub const OOPZ_REJOIN_COOLDOWN: Duration = Duration::from_secs(3);
pub const OOPZ_REJOIN_MAX_ATTEMPTS: u8 = 5;
pub const OOPZ_FALLBACK_MAX_AUDIENCE: usize = 20;
#[cfg(windows)]
pub const RESOLVE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OopzStreamMsg {
    Join {
        target_pid: i64,
        sender_pid: u64,
    },
    Update {
        target_pid: i64,
        sender_pid: u64,
        viewer_pids: Vec<u64>,
        max_limited_audience: u32,
    },
    Leave {
        target_pid: i64,
        sender_pid: u64,
    },
}

#[must_use]
pub fn wire_max_audience(viewer_count: usize, server_limit: u32) -> u32 {
    if server_limit > 0 {
        server_limit
    } else {
        u32::try_from(viewer_count.max(OOPZ_FALLBACK_MAX_AUDIENCE)).unwrap_or(20)
    }
}

#[must_use]
pub fn encode_oopz_join(target_pid: u64, sender_pid: u64) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "messageType": OOPZ_MSG_JOIN,
        "targetPid": target_pid,
        "senderPid": sender_pid,
    }))
    .unwrap_or_default()
}

#[must_use]
pub fn encode_oopz_leave(target_pid: u64, sender_pid: u64) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "messageType": OOPZ_MSG_LEAVE,
        "targetPid": target_pid,
        "senderPid": sender_pid,
    }))
    .unwrap_or_default()
}

#[must_use]
pub fn encode_oopz_update(sender_pid: u64, viewer_pids: &[u64], server_limit: u32) -> Vec<u8> {
    let max_limited = wire_max_audience(viewer_pids.len(), server_limit);
    serde_json::to_vec(&json!({
        "messageType": OOPZ_MSG_UPDATE,
        "targetPid": -1,
        "senderPid": sender_pid,
        "currentUseCommonIds": viewer_pids,
        "maxLimitedAudience": max_limited,
    }))
    .unwrap_or_default()
}

fn parse_i64(v: Option<&Value>) -> Option<i64> {
    match v {
        Some(Value::Number(n)) => n.as_i64(),
        Some(Value::String(s)) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn parse_u64(v: Option<&Value>) -> Option<u64> {
    match v {
        Some(Value::Number(n)) => n.as_u64(),
        Some(Value::String(s)) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
}

fn parse_u32_nonneg(v: Option<&Value>) -> u32 {
    parse_i64(v)
        .filter(|&n| n > 0)
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0)
}

#[must_use]
pub fn decode_oopz_stream_msg(data: &[u8]) -> Option<OopzStreamMsg> {
    let v: Value = serde_json::from_slice(data).ok()?;
    let msg_type = parse_u64(v.get("messageType"))?;
    let target_pid = parse_i64(v.get("targetPid"))?;
    let sender_pid = parse_u64(v.get("senderPid"))?;
    match msg_type {
        1 => (sender_pid > 0).then_some(OopzStreamMsg::Join {
            target_pid,
            sender_pid,
        }),
        4 => (sender_pid > 0).then_some(OopzStreamMsg::Leave {
            target_pid,
            sender_pid,
        }),
        3 => {
            let viewer_pids = v
                .get("currentUseCommonIds")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(|item| parse_u64(Some(item)).filter(|&pid| pid > 0))
                        .collect()
                })
                .unwrap_or_default();
            let max_limited_audience = parse_u32_nonneg(v.get("maxLimitedAudience"));
            Some(OopzStreamMsg::Update {
                target_pid,
                sender_pid,
                viewer_pids,
                max_limited_audience,
            })
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Default)]
pub struct PeerTracker {
    excluded: Vec<String>,
    peers: Vec<String>,
}

impl PeerTracker {
    #[must_use]
    pub fn new(excluded: Vec<String>) -> Self {
        Self {
            excluded,
            peers: Vec::new(),
        }
    }

    pub fn join(&mut self, uid: &str) -> bool {
        if uid.is_empty()
            || self.excluded.iter().any(|x| x == uid)
            || self.peers.iter().any(|x| x == uid)
        {
            return false;
        }
        self.peers.push(uid.to_owned());
        true
    }

    pub fn leave(&mut self, uid: &str) -> bool {
        let before = self.peers.len();
        self.peers.retain(|x| x != uid);
        self.peers.len() != before
    }

    pub fn clear(&mut self) -> bool {
        let had = !self.peers.is_empty();
        self.peers.clear();
        had
    }

    #[must_use]
    pub fn list(&self) -> &[String] {
        &self.peers
    }

    #[must_use]
    pub fn list_with_self(&self, self_uid: &str) -> Vec<String> {
        let mut out = Vec::with_capacity(self.peers.len() + 1);
        if !self_uid.is_empty() {
            out.push(self_uid.to_owned());
        }
        for uid in &self.peers {
            if !out.iter().any(|x| x == uid) {
                out.push(uid.clone());
            }
        }
        out
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostAction {
    None,
    BroadcastOnly,
    Changed,
}

#[derive(Debug, Clone)]
pub struct OopzHostViewers {
    self_pid: u64,
    pids: Vec<u64>,
    last_limit: Option<u32>,
}

impl OopzHostViewers {
    #[must_use]
    pub fn new(self_pid: u64) -> Self {
        Self {
            self_pid,
            pids: Vec::new(),
            last_limit: None,
        }
    }

    pub fn on_stream_msg(&mut self, from_uid: u32, data: &[u8]) -> HostAction {
        if self.self_pid == 0 {
            return HostAction::None;
        }
        match decode_oopz_stream_msg(data) {
            Some(OopzStreamMsg::Join {
                target_pid,
                sender_pid,
            }) if u64::from(from_uid) == sender_pid
                && u64::try_from(target_pid).ok() == Some(self.self_pid)
                && sender_pid > 0
                && sender_pid != self.self_pid =>
            {
                if self.pids.contains(&sender_pid) {
                    HostAction::BroadcastOnly
                } else {
                    self.pids.push(sender_pid);
                    HostAction::Changed
                }
            }
            Some(OopzStreamMsg::Leave {
                target_pid,
                sender_pid,
            }) if u64::from(from_uid) == sender_pid
                && u64::try_from(target_pid).ok() == Some(self.self_pid) =>
            {
                let before = self.pids.len();
                self.pids.retain(|&pid| pid != sender_pid);
                if self.pids.len() == before {
                    HostAction::None
                } else {
                    HostAction::Changed
                }
            }
            _ => HostAction::None,
        }
    }

    pub fn on_peer_left(&mut self, uid: &str) -> bool {
        let Ok(pid) = uid.parse::<u64>() else {
            return false;
        };
        let before = self.pids.len();
        self.pids.retain(|&x| x != pid);
        self.pids.len() != before
    }

    #[must_use]
    pub fn pid_strings(&self) -> Vec<String> {
        self.pids.iter().map(u64::to_string).collect()
    }

    #[must_use]
    pub fn encode_broadcast(&self, server_limit: u32) -> Vec<u8> {
        encode_oopz_update(self.self_pid, &self.pids, server_limit)
    }

    pub fn sync_limit(&mut self, server_limit: u32) -> bool {
        let next = Some(wire_max_audience(self.pids.len(), server_limit));
        if next == self.last_limit {
            return false;
        }
        self.last_limit = next;
        true
    }

    #[must_use]
    pub fn effective_limit(&self) -> Option<u32> {
        Some(
            self.last_limit
                .unwrap_or_else(|| wire_max_audience(self.pids.len(), 0)),
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OopzViewerUpdate {
    pub snapshot: Option<(Vec<String>, Option<u32>)>,
    pub rejoin_payload: Option<Vec<u8>>,
}

#[derive(Debug, Clone)]
pub struct OopzViewerState {
    self_pid: u64,
    anchor_pid: u64,
    acked: bool,
    attempts: u8,
    rejoin_attempts: u8,
    last_rejoin_at: Option<Instant>,
    pids: Vec<u64>,
    limit: Option<u32>,
    has_snapshot: bool,
}

impl OopzViewerState {
    #[must_use]
    pub fn new(self_pid: u64, anchor_pid: u64) -> Self {
        Self {
            self_pid,
            anchor_pid,
            acked: false,
            attempts: 0,
            rejoin_attempts: 0,
            last_rejoin_at: None,
            pids: Vec::new(),
            limit: None,
            has_snapshot: false,
        }
    }

    #[must_use]
    pub fn enabled(&self) -> bool {
        self.self_pid > 0 && self.anchor_pid > 0
    }

    pub fn clear(&mut self) {
        self.acked = false;
        self.attempts = 0;
        self.rejoin_attempts = 0;
        self.last_rejoin_at = None;
        self.pids.clear();
        self.limit = None;
        self.has_snapshot = false;
    }

    #[must_use]
    pub fn on_room_joined(&mut self) -> Vec<u8> {
        self.acked = false;
        self.attempts = 1;
        self.rejoin_attempts = 0;
        self.last_rejoin_at = None;
        self.has_snapshot = false;
        encode_oopz_join(self.anchor_pid, self.self_pid)
    }

    #[must_use]
    pub fn next_retry(&mut self) -> Option<Vec<u8>> {
        if self.acked || self.attempts >= OOPZ_JOIN_MAX_ATTEMPTS {
            return None;
        }
        self.attempts += 1;
        Some(encode_oopz_join(self.anchor_pid, self.self_pid))
    }

    #[must_use]
    pub fn needs_retry(&self) -> bool {
        !self.acked && self.attempts > 0 && self.attempts < OOPZ_JOIN_MAX_ATTEMPTS
    }

    #[must_use]
    pub fn is_acked(&self) -> bool {
        self.acked
    }

    pub fn on_stream_msg(&mut self, from_uid: u32, data: &[u8], now: Instant) -> OopzViewerUpdate {
        if !self.enabled() {
            return OopzViewerUpdate::default();
        }
        let Some(OopzStreamMsg::Update {
            target_pid,
            sender_pid,
            viewer_pids,
            max_limited_audience,
        }) = decode_oopz_stream_msg(data)
        else {
            return OopzViewerUpdate::default();
        };
        if u64::from(from_uid) != sender_pid || target_pid != -1 || sender_pid != self.anchor_pid {
            return OopzViewerUpdate::default();
        }
        let mut next = Vec::new();
        for pid in viewer_pids {
            if pid == 0 || pid == self.anchor_pid || next.contains(&pid) {
                continue;
            }
            next.push(pid);
        }
        let mut rejoin_payload = None;
        if next.contains(&self.self_pid) {
            self.acked = true;
            self.attempts = OOPZ_JOIN_MAX_ATTEMPTS;
            self.rejoin_attempts = 0;
            self.last_rejoin_at = None;
        } else {
            if self.acked {
                self.acked = false;
                self.attempts = OOPZ_JOIN_MAX_ATTEMPTS;
                self.rejoin_attempts = 0;
                self.last_rejoin_at = None;
            }
            if !self.acked
                && self.attempts >= OOPZ_JOIN_MAX_ATTEMPTS
                && self.rejoin_attempts < OOPZ_REJOIN_MAX_ATTEMPTS
                && self
                    .last_rejoin_at
                    .is_none_or(|last| now.saturating_duration_since(last) >= OOPZ_REJOIN_COOLDOWN)
            {
                self.rejoin_attempts += 1;
                self.last_rejoin_at = Some(now);
                rejoin_payload = Some(encode_oopz_join(self.anchor_pid, self.self_pid));
            }
        }
        let next_limit = (max_limited_audience > 0).then_some(max_limited_audience);
        let snapshot = if self.has_snapshot && self.pids == next && self.limit == next_limit {
            None
        } else {
            self.has_snapshot = true;
            self.pids = next;
            self.limit = next_limit;
            Some((self.pids.iter().map(u64::to_string).collect(), self.limit))
        };
        OopzViewerUpdate {
            snapshot,
            rejoin_payload,
        }
    }

    #[must_use]
    pub fn encode_leave(&self) -> Vec<u8> {
        encode_oopz_leave(self.anchor_pid, self.self_pid)
    }
}

#[cfg(windows)]
pub struct ViewerResolver {
    seq: u64,
    tx: mpsc::UnboundedSender<(u64, Vec<ViewerInfo>, Option<u32>)>,
    rx: mpsc::UnboundedReceiver<(u64, Vec<ViewerInfo>, Option<u32>)>,
    task: Option<tokio::task::JoinHandle<()>>,
}

#[cfg(windows)]
impl Default for ViewerResolver {
    fn default() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            seq: 0,
            tx,
            rx,
            task: None,
        }
    }
}

#[cfg(windows)]
impl Drop for ViewerResolver {
    fn drop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

#[cfg(windows)]
impl ViewerResolver {
    pub fn cancel(&mut self) {
        self.seq = self.seq.wrapping_add(1);
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }

    pub fn emit(
        &mut self,
        signaling: &Arc<dyn ShareSignaling>,
        ids: &[String],
        limit: Option<u32>,
    ) -> Vec<ViewerInfo> {
        self.cancel();
        if ids.is_empty() {
            return Vec::new();
        }
        let (snapshot, needs_resolve) = signaling.cached_viewers(ids);
        if needs_resolve {
            let seq = self.seq;
            let sig = Arc::clone(signaling);
            let pending = ids.to_vec();
            let tx = self.tx.clone();
            self.task = Some(tokio::spawn(async move {
                if let Ok(resolved) =
                    tokio::time::timeout(RESOLVE_TIMEOUT, sig.resolve_viewers(&pending)).await
                {
                    let _ = tx.send((seq, resolved, limit));
                }
            }));
        }
        snapshot
    }

    pub async fn next(&mut self) -> (Vec<ViewerInfo>, Option<u32>) {
        loop {
            let Some((seq, viewers, limit)) = self.rx.recv().await else {
                std::future::pending::<()>().await;
                unreachable!()
            };
            if seq == self.seq {
                self.task = None;
                return (viewers, limit);
            }
        }
    }
}

#[cfg(test)]
mod tests;
