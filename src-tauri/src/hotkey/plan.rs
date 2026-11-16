use std::collections::HashMap;

use serde::Serialize;

use super::config::Bindings;
use super::keys::Combo;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(super) enum Status {
    Registered,
    Invalid,
    Duplicate { with: String },
    Failed { message: String },
    Suspended,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Entry {
    pub(super) action: String,
    pub(super) keys: String,
    #[serde(flatten)]
    pub(super) status: Status,
}

pub(super) fn canonical(keys: &str) -> Option<String> {
    Combo::parse(keys).map(|c| c.to_string())
}

pub(super) fn plan(bindings: &Bindings) -> Vec<(Entry, Option<Combo>)> {
    let mut owner: HashMap<Combo, String> = HashMap::new();
    bindings
        .iter()
        .map(|(action, keys)| {
            let Some(c) = Combo::parse(keys) else {
                return (entry(action, keys, Status::Invalid), None);
            };
            if let Some(first) = owner.get(&c) {
                let status = Status::Duplicate {
                    with: first.clone(),
                };
                return (entry(action, keys, status), None);
            }
            owner.insert(c, action.clone());
            (entry(action, keys, Status::Registered), Some(c))
        })
        .collect()
}

fn entry(action: &str, keys: &str, status: Status) -> Entry {
    Entry {
        action: action.to_owned(),
        keys: keys.to_owned(),
        status,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_canonical_form() {
        assert_eq!(
            canonical("Ctrl+Shift+M").as_deref(),
            Some("shift+control+KeyM")
        );
        assert_eq!(
            canonical("control+shift+KeyM").as_deref(),
            Some("shift+control+KeyM")
        );
        assert_eq!(canonical("alt+F5").as_deref(), Some("alt+F5"));
        assert_eq!(canonical("F13").as_deref(), Some("F13"));
        assert_eq!(canonical("super+Digit1").as_deref(), Some("super+Digit1"));
        assert_eq!(canonical("KeyJ").as_deref(), Some("KeyJ"));
        assert_eq!(canonical("j").as_deref(), Some("KeyJ"));
        let c = canonical("shift+alt+Numpad1").unwrap();
        assert_eq!(canonical(&c).as_deref(), Some(c.as_str()));
    }

    #[test]
    fn rejects_bad_combinations() {
        assert!(canonical("").is_none());
        assert!(canonical("control+").is_none());
        assert!(canonical("control+shift").is_none());
        assert!(canonical("control+ShiftLeft").is_none());
        assert!(canonical("KeyA+KeyB").is_none());
        assert!(canonical("nonsense").is_none());
        assert!(canonical("AudioVolumeUp").is_none());
    }

    #[test]
    fn detects_duplicates_and_invalid() {
        let mut b = Bindings::new();
        b.insert("mic.toggle".into(), "control+KeyM".into());
        b.insert("soundpad.a.play".into(), "ctrl+m".into());
        b.insert("soundpad.b.play".into(), "bogus+".into());
        b.insert("soundpad.c.play".into(), "F6".into());
        let p = plan(&b);
        let status: HashMap<_, _> = p
            .iter()
            .map(|(e, _)| (e.action.as_str(), e.status.clone()))
            .collect();
        assert_eq!(status["mic.toggle"], Status::Registered);
        assert_eq!(
            status["soundpad.a.play"],
            Status::Duplicate {
                with: "mic.toggle".into()
            }
        );
        assert_eq!(status["soundpad.b.play"], Status::Invalid);
        assert_eq!(status["soundpad.c.play"], Status::Registered);
        assert_eq!(p.iter().filter(|(_, s)| s.is_some()).count(), 2);
    }

    #[test]
    fn status_serializes_flat() {
        let e = entry(
            "mic.toggle",
            "F1",
            Status::Failed {
                message: "x".into(),
            },
        );
        let v = serde_json::to_value(e).unwrap();
        assert_eq!(v["action"], "mic.toggle");
        assert_eq!(v["status"], "failed");
        assert_eq!(v["message"], "x");
    }
}
