use std::collections::BTreeMap;

use serde_json::{Value, json};

const FILE: &str = "hotkeys.json";
const VERSION: u64 = 1;
const MAX_ACTION: usize = 96;

pub(super) type Bindings = BTreeMap<String, String>;

pub(super) fn valid_action(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_ACTION
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn parse(bytes: &[u8]) -> Bindings {
    let Ok(Value::Object(root)) = serde_json::from_slice::<Value>(bytes) else {
        return Bindings::new();
    };
    let Some(Value::Object(map)) = root.get("bindings") else {
        return Bindings::new();
    };
    map.iter()
        .filter(|(k, _)| valid_action(k))
        .filter_map(|(k, v)| {
            let s = v.as_str()?.trim();
            (!s.is_empty()).then(|| (k.clone(), s.to_owned()))
        })
        .collect()
}

fn serialize(bindings: &Bindings) -> Vec<u8> {
    serde_json::to_vec_pretty(&json!({ "v": VERSION, "bindings": bindings })).unwrap_or_default()
}

pub(super) fn load() -> Bindings {
    crate::storage::config_file(FILE)
        .and_then(|p| std::fs::read(p).ok())
        .map_or_else(Bindings::new, |b| parse(&b))
}

pub(super) fn save(bindings: &Bindings) -> std::io::Result<()> {
    let Some(path) = crate::storage::config_file(FILE) else {
        return Err(std::io::Error::other("数据目录不可用"));
    };
    crate::storage::write(&path, &serialize(bindings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tolerates_corrupt_and_missing_fields() {
        assert!(parse(b"").is_empty());
        assert!(parse(b"{not json").is_empty());
        assert!(parse(b"[]").is_empty());
        assert!(parse(br#"{"v":1}"#).is_empty());
        assert!(parse(br#"{"bindings":3}"#).is_empty());
        let b = parse(
            br#"{"bindings":{"mic.toggle":"control+KeyM","bad id":"KeyA","x":5,"y":"  ","soundpad.a1.play":"F5"}}"#,
        );
        assert_eq!(b.len(), 2);
        assert_eq!(b["mic.toggle"], "control+KeyM");
        assert_eq!(b["soundpad.a1.play"], "F5");
    }

    #[test]
    fn round_trips_with_version() {
        let mut b = Bindings::new();
        b.insert("mic.toggle".into(), "alt+KeyM".into());
        let bytes = serialize(&b);
        let v: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(v["v"], 1);
        assert_eq!(parse(&bytes), b);
    }

    #[test]
    fn validates_action_ids() {
        assert!(valid_action("mic.toggle"));
        assert!(valid_action("soundpad.abc-1_2.play"));
        assert!(!valid_action(""));
        assert!(!valid_action("a b"));
        assert!(!valid_action(&"a".repeat(97)));
    }
}
