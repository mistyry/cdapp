use serde_json::Value;

use crate::voice::{Peer, PeerPatch};

pub(super) fn id_of(v: Option<&Value>) -> Option<String> {
    match v? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

#[must_use]
pub fn parse_peer(v: &Value) -> Option<Peer> {
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default();
    let b = |k: &str| v.get(k).and_then(Value::as_bool);
    let name = [s("displayName"), s("username")]
        .into_iter()
        .find(|n| !n.is_empty())
        .unwrap_or_default();
    Some(Peer {
        id: id_of(v.get("peerId")).or_else(|| id_of(v.get("id")))?,
        name: name.to_owned(),
        avatar: s("avatar").to_owned(),
        device: s("device").to_owned(),
        mic_off: b("pausedProducer").unwrap_or(false),
        headset_off: b("pausedHeadset").unwrap_or(false),
        permission_say: b("permissionSay").unwrap_or(true),
        server_mute: b("isServerMute").unwrap_or(false),
        server_deafen: b("isServerMuteHeadset").unwrap_or(false),
        join_voice: v
            .pointer("/extra/decorations/join_voice")
            .and_then(|x| x.as_u64().or_else(|| x.as_str()?.parse().ok()))
            .filter(|&x| x > 0),
    })
}

#[must_use]
pub fn parse_peer_patch(v: &Value) -> Option<PeerPatch> {
    let b = |k: &str| v.get(k).and_then(Value::as_bool);
    Some(PeerPatch {
        id: id_of(v.get("peerId")).or_else(|| id_of(v.get("id")))?,
        name: v
            .get("displayName")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned),
        mic_off: b("pausedProducer"),
        headset_off: b("pausedHeadset"),
        permission_say: b("permissionSay"),
        server_mute: b("isServerMute"),
        server_deafen: b("isServerMuteHeadset"),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn parses_join_voice_decoration() {
        let p =
            parse_peer(&json!({"peerId": "1", "extra": {"decorations": {"join_voice": 10148}}}))
                .unwrap();
        assert_eq!(p.join_voice, Some(10148));
        let p = parse_peer(&json!({"peerId": "1", "extra": {"decorations": {"join_voice": "0"}}}))
            .unwrap();
        assert_eq!(p.join_voice, None);
        assert_eq!(
            parse_peer(&json!({"peerId": "1"})).unwrap().join_voice,
            None
        );
    }

    #[test]
    fn parses_peers() {
        let p = parse_peer(
            &json!({"peerId": 123, "displayName": "", "username": "成员甲",
            "device": "pc", "pausedProducer": true, "permissionSay": false}),
        )
        .unwrap();
        assert_eq!(p.id, "123");
        assert_eq!(p.name, "成员甲");
        assert!(p.mic_off && !p.permission_say && !p.headset_off);
        assert!(parse_peer(&json!({"peerId": ""})).is_none());
        assert!(
            parse_peer(&json!({"id": "9"})).unwrap().permission_say,
            "缺少 permissionSay 时视为允许发言"
        );
        let patch = parse_peer_patch(&json!({"peerId": "1", "pausedHeadset": true})).unwrap();
        assert_eq!(patch.headset_off, Some(true));
        assert_eq!(patch.mic_off, None);
        let v = serde_json::to_value(&patch).unwrap();
        assert_eq!(v, json!({"id": "1", "headsetOff": true}));
        assert!(parse_peer_patch(&json!({"peerId": ""})).is_none());
    }
}
