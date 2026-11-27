use serde_json::json;

use super::*;
use crate::activity::collector::WindowInfo;

fn proc_info(stem: &str, windows: &[(&str, &str, bool)]) -> RunningProcess {
    let windows: Vec<WindowInfo> = windows
        .iter()
        .map(|(title, class_name, visible)| WindowInfo {
            title: (*title).to_owned(),
            class_name: (*class_name).to_owned(),
            visible: *visible,
        })
        .collect();
    let has_visible_window = windows.iter().any(|w| w.visible);
    RunningProcess {
        pid: 42,
        exe_name: format!("{stem}.exe"),
        exe_lower: format!("{stem}.exe"),
        stem_lower: stem.into(),
        windows,
        has_visible_window,
        first_seen_ms: 1,
    }
}

#[test]
fn kook_catalog_requires_visible_window_and_matches_regex_or_fallback() {
    let cat = KookGameCatalog::from_raw(&json!([
        {
            "id": 3,
            "name": "英雄联盟",
            "type": 0,
            "activity_shown": true,
            "process_name": ["LeagueClientUx", "League of Legends"],
            "window_name": "",
            "window_class_name": ""
        },
        {
            "id": 9_999_001,
            "name": "The Forest of Love",
            "type": 0,
            "activity_shown": true,
            "process_name": ["UnityCrashHandler64"],
            "window_name": "",
            "window_class_name": ""
        },
        {
            "id": 1_305_913,
            "name": "尘白禁区",
            "type": 0,
            "activity_shown": true,
            "process_name": ["game"],
            "window_name": "尘白禁区",
            "window_class_name": "UnrealWindow"
        },
        {
            "id": 2_831_828,
            "name": "新天龙八部",
            "type": 0,
            "activity_shown": true,
            "process_name": ["Game"],
            "window_name": r"^《新天龙八部》\s*[\d.]+$",
            "window_class_name": ""
        },
        {
            "id": 3_000_001,
            "name": "复合正则",
            "type": 0,
            "activity_shown": true,
            "process_name": ["launcher"],
            "window_name": r"^(Alpha|Beta)\s+v\d+\.\d+$",
            "window_class_name": ""
        },
        {
            "id": 3_000_002,
            "name": "非法正则回退",
            "type": 0,
            "activity_shown": true,
            "process_name": ["broken"],
            "window_name": "[unclosed",
            "window_class_name": ""
        }
    ]));

    let crash_windowless = proc_info("unitycrashhandler64", &[]);
    assert!(cat.match_process(&[crash_windowless]).is_none());

    let lol_windowless = proc_info("leagueclientux", &[]);
    assert!(cat.match_process(&[lol_windowless]).is_none());

    let lol_hidden = proc_info("leagueclientux", &[("League of Legends", "RCLIENT", false)]);
    assert!(cat.match_process(&[lol_hidden]).is_none());

    let lol_visible = proc_info("leagueclientux", &[("League of Legends", "RCLIENT", true)]);
    assert_eq!(cat.match_process(&[lol_visible]).unwrap().id, 3);

    let wrong_class = proc_info("game", &[("尘白禁区", "UnityWndClass", true)]);
    assert!(cat.match_process(&[wrong_class]).is_none());

    let right_game = proc_info("game", &[("尘白禁区", "UnrealWindow", true)]);
    assert_eq!(cat.match_process(&[right_game]).unwrap().id, 1_305_913);

    let tlbb = proc_info("game", &[("《新天龙八部》 3.69.1102", "", true)]);
    assert_eq!(cat.match_process(&[tlbb]).unwrap().id, 2_831_828);

    let regex_hit = proc_info("launcher", &[("Beta v2.4", "", true)]);
    assert_eq!(cat.match_process(&[regex_hit]).unwrap().id, 3_000_001);

    let fallback_hit = proc_info("broken", &[("prefix [unclosed suffix", "", true)]);
    assert_eq!(cat.match_process(&[fallback_hit]).unwrap().id, 3_000_002);
}

#[test]
fn kook_catalog_matches_untitled_visible_window_by_class_name() {
    let cat = KookGameCatalog::from_raw(&json!([
        {
            "id": 5001,
            "name": "类名匹配游戏",
            "type": 0,
            "activity_shown": true,
            "process_name": ["engine"],
            "window_name": "",
            "window_class_name": "UnrealWindow"
        },
        {
            "id": 5002,
            "name": "需要标题游戏",
            "type": 0,
            "activity_shown": true,
            "process_name": ["titled"],
            "window_name": "必须有标题",
            "window_class_name": "UnrealWindow"
        }
    ]));

    let untitled_visible = proc_info("engine", &[("", "UnrealWindow", true)]);
    assert_eq!(cat.match_process(&[untitled_visible]).unwrap().id, 5001);

    let untitled_hidden = proc_info("engine", &[("", "UnrealWindow", false)]);
    assert!(cat.match_process(&[untitled_hidden]).is_none());

    let missing_title = proc_info("titled", &[("", "UnrealWindow", true)]);
    assert!(cat.match_process(&[missing_title]).is_none());
}

#[test]
fn kook_catalog_forward_order_and_custom_priority() {
    let cat = KookGameCatalog::from_raw(&json!([
        {
            "id": 10,
            "name": "早期官方游戏",
            "type": 0,
            "activity_shown": true,
            "process_name": ["first"],
            "window_name": "",
            "window_class_name": ""
        },
        {
            "id": 20,
            "name": "后期官方游戏",
            "type": 0,
            "activity_shown": true,
            "process_name": ["second"],
            "window_name": "",
            "window_class_name": ""
        },
        {
            "id": 30,
            "name": "自定义应用",
            "type": 1,
            "activity_shown": true,
            "process_name": ["custom"],
            "window_name": "",
            "window_class_name": ""
        }
    ]));

    let p1 = proc_info("first", &[("First", "", true)]);
    let p2 = proc_info("second", &[("Second", "", true)]);
    assert_eq!(cat.match_process(&[p1.clone(), p2.clone()]).unwrap().id, 10);

    let p3 = proc_info("custom", &[("Custom", "", true)]);
    assert_eq!(cat.match_process(&[p1, p2, p3]).unwrap().id, 30);
}

#[test]
fn oopz_catalog_requires_visible_window_and_prioritizes_exes_over_windows() {
    let cat = OopzGameCatalog::from_raw(&json!([
        {
            "id": 1,
            "name": "Oopz",
            "cnName": "Oopz",
            "exesLow": ["oopz.exe"],
            "windows": null,
            "isAutoMatch": false
        },
        {
            "id": 35582,
            "name": "League of Legends",
            "cnName": "英雄联盟",
            "exesLow": ["leagueclientux.exe", " leagueclientuxrender.exe"],
            "windows": ["league of legends"],
            "isAutoMatch": true
        },
        {
            "id": 40001,
            "name": "Valorant",
            "cnName": "无畏契约",
            "exesLow": ["valorant-win64-shipping.exe"],
            "windows": ["valorant"],
            "isAutoMatch": true
        },
        {
            "id": 40002,
            "name": "Counter-Strike 2",
            "cnName": "反恐精英2",
            "exesLow": ["bin/cs2"],
            "windows": [],
            "isAutoMatch": true
        }
    ]));

    let oopz = proc_info("oopz", &[("Oopz", "", true)]);
    assert!(cat.match_process(&[oopz]).is_none());

    let bg_daemon = proc_info("leagueclientux", &[]);
    assert!(cat.match_process(&[bg_daemon]).is_none());

    let hidden_only = proc_info("leagueclientux", &[("League of Legends", "", false)]);
    assert!(cat.match_process(&[hidden_only]).is_none());

    let by_win = proc_info("other", &[("League of Legends", "", true)]);
    assert_eq!(
        cat.match_process(std::slice::from_ref(&by_win)).unwrap().id,
        35582
    );

    let by_exe = proc_info("valorant-win64-shipping", &[("Client", "", true)]);
    let hit = cat.match_process(&[by_win, by_exe]).unwrap();
    assert_eq!(hit.id, 40001);
    assert_eq!(hit.name, "无畏契约");

    let by_stem = proc_info("cs2", &[("Counter-Strike 2", "", true)]);
    let hit = cat.match_process(&[by_stem]).unwrap();
    assert_eq!(hit.id, 40002);
    assert_eq!(hit.name, "反恐精英2");
    assert_eq!(
        cat.official_name_for_process(&proc_info("cs2", &[("Counter-Strike 2", "", true)])),
        Some("反恐精英2".into())
    );
}

#[test]
fn kook_catalog_custom_hidden_recency_and_mutation_helpers() {
    let mut empty = KookGameCatalog::default();
    assert!(!empty.is_loaded());
    let added = KookGameEntry::from_value(&json!({
        "id": 9001,
        "name": "自定义A",
        "type": 1,
        "game_type": 0,
        "process_name": ["CustomApp.EXE"],
        "activity_shown": true,
        "hidden": false,
        "created_at": 100
    }))
    .unwrap();
    empty.upsert_entry(added);
    assert!(!empty.is_loaded());
    assert_eq!(empty.find_custom_by_process("customapp").len(), 1);

    let mut cat = KookGameCatalog::from_raw(&json!([
        {
            "id": 3,
            "name": "英雄联盟",
            "type": 0,
            "activity_shown": true,
            "hidden": false,
            "process_name": ["LeagueClientUx"],
            "created_at": 10
        },
        {
            "id": 200,
            "name": "旧自定义",
            "type": 1,
            "activity_shown": true,
            "hidden": false,
            "process_name": ["app_a"],
            "created_at": 100
        },
        {
            "id": 201,
            "name": "新自定义",
            "type": 1,
            "activity_shown": true,
            "hidden": false,
            "process_name": ["app_b"],
            "created_at": 200
        },
        {
            "id": 202,
            "name": "已隐藏自定义",
            "type": 1,
            "activity_shown": true,
            "hidden": true,
            "process_name": ["app_c"],
            "created_at": 999
        }
    ]));
    assert!(cat.is_loaded());

    let p_lol = proc_info("leagueclientux", &[("League of Legends", "", true)]);
    let p_a = proc_info("app_a", &[("A", "", true)]);
    let p_b = proc_info("app_b", &[("B", "", true)]);
    let p_c = proc_info("app_c", &[("C", "", true)]);

    assert_eq!(
        cat.official_name_for_process(&p_lol).as_deref(),
        Some("英雄联盟")
    );
    assert_eq!(cat.official_name_for_process(&p_a), None);

    assert_eq!(
        cat.match_process(&[p_lol.clone(), p_a.clone(), p_b.clone(), p_c.clone()])
            .unwrap()
            .id,
        201
    );

    assert!(cat.set_custom_hidden(201, true));
    assert_eq!(
        cat.match_process(&[p_lol.clone(), p_a.clone(), p_b.clone(), p_c.clone()])
            .unwrap()
            .id,
        200
    );

    assert!(cat.remove_by_id(200));
    assert_eq!(cat.match_process(&[p_lol, p_a, p_b, p_c]).unwrap().id, 3);
}

#[test]
fn kook_catalog_normalizes_path_prefixed_custom_processes() {
    let with_paths = KookGameCatalog::from_raw(&json!([
        {
            "id": 9101,
            "name": "路径进程A",
            "type": 1,
            "activity_shown": true,
            "hidden": false,
            "process_name": [r"C:\Program Files\Demo\AppOne.EXE"],
            "created_at": 10
        },
        {
            "id": 9102,
            "name": "路径进程B",
            "type": 1,
            "activity_shown": true,
            "hidden": false,
            "process_name": ["/opt/bin/AppTwo.exe "],
            "created_at": 20
        }
    ]));
    assert_eq!(with_paths.find_custom_by_process("appone").len(), 1);
    assert_eq!(with_paths.find_custom_by_process("apptwo").len(), 1);
}
