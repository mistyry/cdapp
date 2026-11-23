use serde::Serialize;

use super::health::{DownStats, Quality, UpStats};
use crate::audio::mic::MicStatus;

#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Peer {
    pub id: String,
    pub name: String,
    pub avatar: String,
    pub device: String,
    pub mic_off: bool,
    pub headset_off: bool,
    pub permission_say: bool,
    pub server_mute: bool,
    pub server_deafen: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub join_voice: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PeerPatch {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mic_off: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub headset_off: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission_say: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_mute: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_deafen: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Connecting,
    Connected,
    Reconnecting,
    Disconnected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EndReason {
    Left,
    Replaced,
    Exited,
    Kicked,
    JoinFailed,
    Lost,
    Unauthorized,
    Password,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum VoiceEvent {
    State {
        phase: Phase,
        #[serde(skip_serializing_if = "Option::is_none")]
        reason: Option<EndReason>,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        attempt: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        max: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        retry_in_ms: Option<u64>,
    },
    Joined {
        me: Peer,
        peers: Vec<Peer>,
    },
    PeerJoined {
        peer: Peer,
    },
    PeerLeft {
        id: String,
    },
    PeerChanged {
        patch: PeerPatch,
    },
    Mic {
        status: MicStatus,
        muted: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        device: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    MicLevel {
        level: u8,
    },
    Output {
        deafened: bool,
        active: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        device: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    Speaking {
        ids: Vec<String>,
    },
    Link {
        #[serde(skip_serializing_if = "Option::is_none")]
        quality: Option<Quality>,
        #[serde(skip_serializing_if = "Option::is_none")]
        up: Option<UpStats>,
        #[serde(skip_serializing_if = "Option::is_none")]
        rtt: Option<u32>,
        down: DownStats,
    },
}

impl VoiceEvent {
    #[must_use]
    pub fn state(phase: Phase, reason: Option<EndReason>, message: Option<String>) -> Self {
        Self::State {
            phase,
            reason,
            message,
            attempt: None,
            max: None,
            retry_in_ms: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn events_serialize_for_frontend() {
        let v = serde_json::to_value(VoiceEvent::state(
            Phase::Disconnected,
            Some(EndReason::Replaced),
            None,
        ))
        .unwrap();
        assert_eq!(
            v,
            json!({"type": "state", "phase": "disconnected", "reason": "replaced"})
        );
        let v = serde_json::to_value(VoiceEvent::PeerLeft { id: "1".into() }).unwrap();
        assert_eq!(v, json!({"type": "peer_left", "id": "1"}));
        let v = serde_json::to_value(VoiceEvent::State {
            phase: Phase::Reconnecting,
            reason: None,
            message: None,
            attempt: Some(2),
            max: Some(3),
            retry_in_ms: Some(2000),
        })
        .unwrap();
        assert_eq!(
            v,
            json!({"type": "state", "phase": "reconnecting", "attempt": 2, "max": 3, "retry_in_ms": 2000})
        );
    }
}
