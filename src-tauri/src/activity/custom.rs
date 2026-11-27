use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Serialize;

use super::catalog::KookGameEntry;
use super::collector::is_ignored_stem;
use super::music::MusicPlayer;
use super::store::CustomActivityRule;
use crate::error::{AppError, AppResult};

pub const MAX_DISPLAY_NAME_CHARS: usize = 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningAppCandidate {
    pub process_name: String,
    pub exe_name: String,
    pub suggested_name: String,
    pub window_title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)]
pub struct CustomActivityItem {
    pub process_name: String,
    pub display_name: String,
    pub hidden: bool,
    pub updated_at: i64,
    pub running: bool,
    pub active: bool,
    pub kook_id: Option<i64>,
    pub local: bool,
}

#[must_use]
pub fn now_sec() -> i64 {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    i64::try_from(secs).unwrap_or(i64::MAX)
}

pub fn normalize_process_name(raw: &str) -> AppResult<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Other("进程名不能为空".into()));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(AppError::Other("进程名格式无效".into()));
    }
    let base = trimmed.rsplit(['/', '\\']).next().unwrap_or(trimmed).trim();
    if base.is_empty() {
        return Err(AppError::Other("进程名不能为空".into()));
    }
    let lower = base.to_ascii_lowercase();
    let stem = lower.strip_suffix(".exe").unwrap_or(&lower).trim();
    if stem.is_empty() {
        return Err(AppError::Other("进程名不能为空".into()));
    }
    if is_ignored_stem(stem) {
        return Err(AppError::Other("不支持添加该系统进程".into()));
    }
    if MusicPlayer::from_process_stem(stem).is_some() {
        return Err(AppError::Other("不支持添加音乐播放器进程".into()));
    }
    Ok(stem.to_owned())
}

pub fn normalize_display_name(raw: &str) -> AppResult<String> {
    if raw.chars().any(char::is_control) {
        return Err(AppError::Other("显示名称不能包含控制字符".into()));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Other("显示名称不能为空".into()));
    }
    if trimmed.chars().count() > MAX_DISPLAY_NAME_CHARS {
        return Err(AppError::Other("显示名称不能超过 32 个字符".into()));
    }
    Ok(trimmed.to_owned())
}

#[must_use]
pub fn merge_custom_items<S1: BuildHasher, S2: BuildHasher>(
    local_rules: &[CustomActivityRule],
    kook_custom: &[&KookGameEntry],
    running_stems: &HashSet<String, S1>,
    active_processes: &HashSet<String, S2>,
) -> Vec<CustomActivityItem> {
    let mut kook_by_proc: HashMap<String, &KookGameEntry> = HashMap::new();
    for &entry in kook_custom {
        if !entry.activity_shown {
            continue;
        }
        for raw_proc in &entry.process_names {
            let Ok(stem) = normalize_process_name(raw_proc) else {
                continue;
            };
            let replace = kook_by_proc.get(&stem).is_none_or(|prev| {
                (!entry.hidden, entry.created_at, entry.id)
                    > (!prev.hidden, prev.created_at, prev.id)
            });
            if replace {
                kook_by_proc.insert(stem, entry);
            }
        }
    }

    let mut items_by_proc: HashMap<String, CustomActivityItem> = HashMap::new();
    for (stem, entry) in &kook_by_proc {
        let running = running_stems.contains(stem);
        let active = !entry.hidden && running && active_processes.contains(stem);
        items_by_proc.insert(
            stem.clone(),
            CustomActivityItem {
                process_name: stem.clone(),
                display_name: entry.name.clone(),
                hidden: entry.hidden,
                updated_at: entry.created_at,
                running,
                active,
                kook_id: Some(entry.id),
                local: false,
            },
        );
    }

    for rule in local_rules {
        let Ok(stem) = normalize_process_name(&rule.process_name) else {
            continue;
        };
        let kook_id = kook_by_proc.get(&stem).map(|e| e.id);
        let running = running_stems.contains(&stem);
        let active = !rule.hidden && running && active_processes.contains(&stem);
        items_by_proc.insert(
            stem.clone(),
            CustomActivityItem {
                process_name: stem,
                display_name: rule.display_name.clone(),
                hidden: rule.hidden,
                updated_at: rule.updated_at,
                running,
                active,
                kook_id,
                local: true,
            },
        );
    }

    let mut out: Vec<CustomActivityItem> = items_by_proc.into_values().collect();
    out.sort_by(|a, b| {
        (
            a.hidden,
            !a.running,
            Reverse(a.updated_at),
            a.process_name.as_str(),
        )
            .cmp(&(
                b.hidden,
                !b.running,
                Reverse(b.updated_at),
                b.process_name.as_str(),
            ))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kook_entry(
        id: i64,
        proc_name: &str,
        name: &str,
        hidden: bool,
        created_at: i64,
    ) -> KookGameEntry {
        KookGameEntry {
            id,
            name: name.into(),
            process_names: vec![proc_name.into()],
            window_name: String::new(),
            window_name_regex: None,
            window_class_name: String::new(),
            is_custom: true,
            is_application: false,
            activity_shown: true,
            hidden,
            created_at,
        }
    }

    #[test]
    fn normalize_process_name_extracts_stem_and_rejects_system_or_music() {
        assert_eq!(
            normalize_process_name(r" C:\Program Files\Demo\MyApp.EXE ").unwrap(),
            "myapp"
        );
        assert_eq!(normalize_process_name("/opt/bin/Code.exe").unwrap(), "code");
        assert_eq!(normalize_process_name("blender").unwrap(), "blender");

        for bad in [
            "",
            "   ",
            ".exe",
            "C:\\dir\\",
            "app\n.exe",
            "explorer.exe",
            "conhost.exe",
            "powershell.exe",
            "dllhost.exe",
            "chsime.exe",
            "dwm.exe",
            "cdapp.exe",
            "cloudmusic.exe",
            "Spotify.EXE",
            "qqmusic",
        ] {
            assert!(normalize_process_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn normalize_display_name_validates_trim_control_chars_and_unicode_len() {
        assert_eq!(normalize_display_name("  实机测试  ").unwrap(), "实机测试");
        let len_32 = "测".repeat(32);
        assert_eq!(normalize_display_name(&len_32).unwrap(), len_32);

        let len_33 = "测".repeat(33);
        assert!(normalize_display_name(&len_33).is_err());
        assert!(normalize_display_name("").is_err());
        assert!(normalize_display_name("   ").is_err());
        assert!(normalize_display_name("a\nb").is_err());
        assert!(normalize_display_name("a\rb").is_err());
        assert!(normalize_display_name("a\tb").is_err());
        assert!(normalize_display_name("\nabc").is_err());
    }

    #[test]
    fn merge_custom_items_dedupes_merges_and_sorts() {
        let e1 = kook_entry(101, "code", "旧云端名", false, 100);
        let e2 = kook_entry(102, "code", "新云端名", false, 200);
        let e3 = kook_entry(103, "photoshop", "Adobe Photoshop", false, 150);
        let e4 = kook_entry(104, "hiddencloud", "云端隐藏项", true, 500);

        let local = vec![
            CustomActivityRule {
                process_name: "code".into(),
                display_name: "本地覆盖名".into(),
                hidden: false,
                updated_at: 300,
            },
            CustomActivityRule {
                process_name: "blender".into(),
                display_name: "本地建模".into(),
                hidden: false,
                updated_at: 250,
            },
            CustomActivityRule {
                process_name: "hiddenlocal".into(),
                display_name: "本地隐藏".into(),
                hidden: true,
                updated_at: 999,
            },
        ];
        let running = HashSet::from(["code".to_owned(), "photoshop".to_owned()]);
        let active = HashSet::from(["code".to_owned()]);
        let items = merge_custom_items(&local, &[&e1, &e2, &e3, &e4], &running, &active);

        let names: Vec<&str> = items.iter().map(|i| i.process_name.as_str()).collect();
        assert_eq!(
            names,
            vec!["code", "photoshop", "blender", "hiddenlocal", "hiddencloud"]
        );

        assert_eq!(items[0].display_name, "本地覆盖名");
        assert_eq!(items[0].kook_id, Some(102));
        assert!(items[0].running);
        assert!(items[0].active);
        assert!(items[0].local);

        assert_eq!(items[1].display_name, "Adobe Photoshop");
        assert_eq!(items[1].kook_id, Some(103));
        assert!(items[1].running);
        assert!(!items[1].active);
        assert!(!items[1].local);

        assert_eq!(items[2].kook_id, None);
        assert!(!items[2].running);
        assert!(items[2].local);

        assert!(items[3].hidden);
        assert!(items[3].local);
        assert!(items[4].hidden);
        assert!(!items[4].local);

        let mut not_shown = kook_entry(105, "invisible", "不展示项", false, 999);
        not_shown.activity_shown = false;
        let mut multi_proc = kook_entry(106, "explorer.exe", "多进程云端", false, 400);
        multi_proc.process_names =
            vec!["explorer.exe".into(), "alpha.exe".into(), "beta.exe".into()];
        let extra = merge_custom_items(
            &[],
            &[&not_shown, &multi_proc],
            &HashSet::new(),
            &HashSet::new(),
        );
        let extra_procs: Vec<&str> = extra.iter().map(|i| i.process_name.as_str()).collect();
        assert_eq!(extra_procs, vec!["alpha", "beta"]);
        assert!(
            extra
                .iter()
                .all(|i| i.kook_id == Some(106) && i.display_name == "多进程云端")
        );
    }
}
