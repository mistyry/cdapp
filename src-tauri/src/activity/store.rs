use std::collections::HashMap;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::custom::{normalize_display_name, normalize_process_name};

const FILE: &str = "activity.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ActivityPrefs {
    pub enabled: bool,
    pub detect_game: bool,
    pub detect_music: bool,
}

impl Default for ActivityPrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            detect_game: true,
            detect_music: true,
        }
    }
}

impl ActivityPrefs {
    #[cfg(test)]
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Self {
        serde_json::from_slice::<Self>(bytes).unwrap_or_default()
    }

    #[must_use]
    pub fn active(self) -> bool {
        self.enabled && (self.detect_game || self.detect_music)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomActivityRule {
    pub process_name: String,
    pub display_name: String,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ActivityStoreData {
    #[serde(flatten)]
    pub prefs: ActivityPrefs,
    #[serde(default)]
    pub custom_games: Vec<CustomActivityRule>,
}

impl ActivityStoreData {
    #[must_use]
    pub fn parse(bytes: &[u8]) -> Self {
        let Ok(val) = serde_json::from_slice::<Value>(bytes) else {
            return Self::default();
        };
        let prefs = parse_prefs_value(&val);
        let custom_games = parse_custom_games(&val);
        Self {
            prefs,
            custom_games,
        }
    }
}

fn parse_prefs_value(val: &Value) -> ActivityPrefs {
    let mut prefs = ActivityPrefs::default();
    if let Some(v) = val.get("enabled").and_then(Value::as_bool) {
        prefs.enabled = v;
    }
    if let Some(v) = val.get("detectGame").and_then(Value::as_bool) {
        prefs.detect_game = v;
    }
    if let Some(v) = val.get("detectMusic").and_then(Value::as_bool) {
        prefs.detect_music = v;
    }
    prefs
}

fn parse_custom_games(val: &Value) -> Vec<CustomActivityRule> {
    let Some(arr) = val.get("customGames").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut deduped: HashMap<String, CustomActivityRule> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    for item in arr {
        let Ok(raw) = serde_json::from_value::<CustomActivityRule>(item.clone()) else {
            continue;
        };
        let Ok(process_name) = normalize_process_name(&raw.process_name) else {
            continue;
        };
        let Ok(display_name) = normalize_display_name(&raw.display_name) else {
            continue;
        };
        let rule = CustomActivityRule {
            process_name: process_name.clone(),
            display_name,
            hidden: raw.hidden,
            updated_at: raw.updated_at,
        };
        if let Some(existing) = deduped.get_mut(&process_name) {
            if rule.updated_at >= existing.updated_at {
                *existing = rule;
            }
        } else {
            order.push(process_name.clone());
            deduped.insert(process_name, rule);
        }
    }
    order
        .into_iter()
        .filter_map(|k| deduped.remove(&k))
        .collect()
}

#[must_use]
pub fn load_data() -> ActivityStoreData {
    crate::storage::read_config(FILE)
        .map_or_else(ActivityStoreData::default, |b| ActivityStoreData::parse(&b))
}

fn save_data_with(path: Option<&Path>, data: &ActivityStoreData) -> io::Result<()> {
    let path = path.ok_or_else(|| io::Error::other("数据目录不可用"))?;
    crate::storage::write(path, &crate::storage::json_bytes(data)?)
}

pub fn save_data(data: &ActivityStoreData) -> io::Result<()> {
    let path = crate::storage::config_file(FILE);
    save_data_with(path.as_deref(), data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_defaults_and_round_trips() {
        assert_eq!(ActivityPrefs::parse(b"invalid"), ActivityPrefs::default());
        assert_eq!(ActivityPrefs::parse(b"{}"), ActivityPrefs::default());
        let parsed =
            ActivityPrefs::parse(br#"{"enabled":true,"detectGame":false,"detectMusic":true}"#);
        assert_eq!(
            parsed,
            ActivityPrefs {
                enabled: true,
                detect_game: false,
                detect_music: true,
            }
        );
        assert!(parsed.active());
        assert!(
            !ActivityPrefs {
                enabled: false,
                detect_game: true,
                detect_music: true,
            }
            .active()
        );
        assert!(
            !ActivityPrefs {
                enabled: true,
                detect_game: false,
                detect_music: false,
            }
            .active()
        );
    }

    #[test]
    fn parse_store_data_tolerates_legacy_corrupt_and_dedupes_rules() {
        assert_eq!(
            ActivityStoreData::parse(b"not-json"),
            ActivityStoreData::default()
        );

        let legacy = br#"{"v":1,"enabled":false,"detectGame":true,"detectMusic":false}"#;
        let parsed_legacy = ActivityStoreData::parse(legacy);
        assert_eq!(
            parsed_legacy,
            ActivityStoreData {
                prefs: ActivityPrefs {
                    enabled: false,
                    detect_game: true,
                    detect_music: false,
                },
                custom_games: Vec::new(),
            }
        );

        let mixed = r#"{
            "v": 1,
            "enabled": true,
            "detectGame": false,
            "detectMusic": true,
            "customGames": [
                {"processName": "MyApp.EXE", "displayName": " 旧名 ", "hidden": false, "updatedAt": 10},
                {"processName": "C:\\bin\\myapp.exe", "displayName": "新名", "hidden": true, "updatedAt": 20},
                {"processName": "explorer.exe", "displayName": "非法系统进程", "updatedAt": 30},
                {"processName": "cloudmusic.exe", "displayName": "非法音乐", "updatedAt": 30},
                {"processName": "okproc", "displayName": "含\n换行", "updatedAt": 30},
                {"processName": 123, "displayName": "坏结构"},
                {"processName": "Blender", "displayName": "建模中", "updatedAt": 15}
            ]
        }"#
        .as_bytes();
        let parsed = ActivityStoreData::parse(mixed);
        assert_eq!(
            parsed.prefs,
            ActivityPrefs {
                enabled: true,
                detect_game: false,
                detect_music: true,
            }
        );
        assert_eq!(
            parsed.custom_games,
            vec![
                CustomActivityRule {
                    process_name: "myapp".into(),
                    display_name: "新名".into(),
                    hidden: true,
                    updated_at: 20,
                },
                CustomActivityRule {
                    process_name: "blender".into(),
                    display_name: "建模中".into(),
                    hidden: false,
                    updated_at: 15,
                },
            ]
        );
    }

    #[test]
    fn save_data_writes_versioned_json_preserves_custom_games_and_errors_without_dir() {
        let data = ActivityStoreData {
            prefs: ActivityPrefs {
                enabled: true,
                detect_game: false,
                detect_music: true,
            },
            custom_games: vec![CustomActivityRule {
                process_name: "code".into(),
                display_name: "写代码".into(),
                hidden: false,
                updated_at: 1_700_000_000,
            }],
        };
        let bytes = crate::storage::json_bytes(&data).unwrap();
        let val: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(val["v"], 1);
        assert_eq!(val["enabled"], true);
        assert_eq!(val["detectGame"], false);
        assert_eq!(val["customGames"][0]["processName"], "code");
        assert_eq!(val["customGames"][0]["displayName"], "写代码");
        assert_eq!(ActivityStoreData::parse(&bytes), data);

        let err = save_data_with(None, &data).unwrap_err();
        assert_eq!(err.to_string(), "数据目录不可用");

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config").join(FILE);
        save_data_with(Some(&file), &data).unwrap();
        let disk = std::fs::read(&file).unwrap();
        let disk_val: Value = serde_json::from_slice(&disk).unwrap();
        assert_eq!(disk_val["v"], 1);
        assert_eq!(ActivityStoreData::parse(&disk), data);
        assert!(!file.with_extension("tmp").exists());
    }
}
