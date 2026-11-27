use super::*;

fn mk_proc(pid: u32, exe_name: &str, windows: &[(&str, &str, bool)]) -> RunningProcess {
    let exe_lower = exe_name.to_ascii_lowercase();
    let stem_lower = exe_lower
        .strip_suffix(".exe")
        .unwrap_or(&exe_lower)
        .to_owned();
    let wins: Vec<WindowInfo> = windows
        .iter()
        .map(|(title, class_name, visible)| WindowInfo {
            title: (*title).to_owned(),
            class_name: (*class_name).to_owned(),
            visible: *visible,
        })
        .collect();
    let has_visible_window = wins.iter().any(|w| w.visible);
    RunningProcess {
        pid,
        exe_name: exe_name.to_owned(),
        exe_lower,
        stem_lower,
        windows: wins,
        has_visible_window,
        first_seen_ms: 1,
    }
}

#[test]
fn ignored_window_filters_system_classes_and_hidden_prefixes() {
    assert!(is_ignored_window("anything", "IME", false));
    assert!(is_ignored_window(
        "anything",
        "GDI+ Hook Window Class",
        false
    ));
    assert!(is_ignored_window("anything", "OleMainThreadWndClass", true));
    assert!(is_ignored_window("anything", "CicMarshalWndClass", false));
    assert!(is_ignored_window("anything", "tooltips_class32", false));
    assert!(is_ignored_window(
        "anything",
        "MSO_BORDEREFFECT_WINDOW_CLASS",
        false
    ));

    assert!(is_ignored_window("Default IME", "CustomClass", false));
    assert!(is_ignored_window("MSCTFIME UI", "CustomClass", false));
    assert!(is_ignored_window(
        "OleMainThreadWndName",
        "CustomClass",
        false
    ));
    assert!(is_ignored_window("CiceroUIWndFrame", "CustomClass", false));
    assert!(is_ignored_window("AngleHiddenWindow", "CustomClass", false));
    assert!(is_ignored_window(
        "MCI command handling window",
        "CustomClass",
        false
    ));

    assert!(is_ignored_window(
        "GDI+ Window (cloudmusic.exe)",
        "CustomClass",
        false
    ));
    assert!(is_ignored_window(
        "NetBroadcastEventWindow.2.0.0.0.1234",
        "CustomClass",
        false
    ));

    assert!(!is_ignored_window(
        "晴天 - 周杰伦",
        "OrpheusBrowserHost",
        true
    ));
    assert!(!is_ignored_window(
        "晴天 - 周杰伦",
        "OrpheusBrowserHost",
        false
    ));
    assert!(!is_ignored_window("英雄联盟", "RCLIENT", true));
    assert!(!is_ignored_window("中", "CustomClass", false));
}

#[test]
fn untitled_visible_window_with_valid_class_is_not_ignored() {
    assert!(!is_ignored_window("", "UnrealWindow", true));
    assert!(!is_ignored_window("   ", "UnityWndClass", true));
    assert!(is_ignored_window("", "IME", true));
    assert!(is_ignored_window("", "Shell_TrayWnd", true));
    assert!(is_ignored_window("", "Progman", true));
}

#[test]
fn ignored_stems_excludes_system_helpers_and_crash_handlers() {
    for stem in [
        "unitycrashhandler64",
        "unitycrashhandler32",
        "crashreporter",
        "crashpad_handler",
        "codcrashhandler",
        "vanguardcrashhandler",
        "lorcrashhandler64",
        "conhost",
        "powershell",
        "dllhost",
        "chsime",
        "dwm",
    ] {
        assert!(is_ignored_stem(stem), "{stem} should be ignored");
    }
    assert!(!is_ignored_stem("leagueclientux"));
    assert!(!is_ignored_stem("cloudmusic"));
}

#[test]
fn build_running_candidates_filters_dedupes_and_prioritizes_suggested_name() {
    let long_title = "超长窗口标题".repeat(8);
    let procs = vec![
        mk_proc(1, "explorer.exe", &[("Desktop", "Progman", true)]),
        mk_proc(2, "cloudmusic.exe", &[("晴天 - 周杰伦", "Orpheus", true)]),
        mk_proc(3, "hiddenonly.exe", &[("Hidden", "Wnd", false)]),
        mk_proc(4, "untitled.exe", &[("", "UnrealWindow", true)]),
        mk_proc(
            10,
            "LeagueClientUx.exe",
            &[("League of Legends", "RCLIENT", true)],
        ),
        mk_proc(11, "Code.exe", &[("", "Chrome_WidgetWin_1", true)]),
        mk_proc(
            12,
            "Code.exe",
            &[("main.rs - cdapp", "Chrome_WidgetWin_1", true)],
        ),
        mk_proc(
            13,
            "Code.exe",
            &[("second window", "Chrome_WidgetWin_1", true)],
        ),
        mk_proc(14, "ProdOnly.exe", &[("Work", "Main", true)]),
        mk_proc(15, "LongWin.exe", &[(&long_title, "Main", true)]),
        mk_proc(16, "BareStem.exe", &[("\t\n", "Main", true)]),
    ];

    let candidates = build_running_candidates(
        procs,
        |p| (p.stem_lower == "leagueclientux").then(|| "英雄联盟".into()),
        |pid| match pid {
            10 => ProcessMetadata {
                file_description: Some("Riot Client".into()),
                product_name: Some("LoL".into()),
            },
            12 => ProcessMetadata {
                file_description: Some("Visual Studio Code".into()),
                product_name: Some("Code".into()),
            },
            14 => ProcessMetadata {
                file_description: Some("Electron".into()),
                product_name: Some("My Product".into()),
            },
            15 => ProcessMetadata {
                file_description: Some("Python".into()),
                product_name: Some("Python".into()),
            },
            _ => ProcessMetadata::default(),
        },
    );

    let by_proc: HashMap<&str, &RunningAppCandidate> = candidates
        .iter()
        .map(|c| (c.process_name.as_str(), c))
        .collect();
    assert_eq!(by_proc.len(), 4);
    assert!(!by_proc.contains_key("explorer"));
    assert!(!by_proc.contains_key("cloudmusic"));
    assert!(!by_proc.contains_key("hiddenonly"));
    assert!(!by_proc.contains_key("untitled"));
    assert!(!by_proc.contains_key("barestem"));

    assert_eq!(by_proc["leagueclientux"].suggested_name, "英雄联盟");
    assert_eq!(by_proc["leagueclientux"].exe_name, "LeagueClientUx.exe");

    assert_eq!(by_proc["code"].suggested_name, "Visual Studio Code");
    assert_eq!(by_proc["code"].window_title, "main.rs - cdapp");

    assert_eq!(by_proc["prodonly"].suggested_name, "My Product");

    assert_eq!(by_proc["longwin"].suggested_name.chars().count(), 32);
    assert_eq!(
        by_proc["longwin"].suggested_name,
        long_title.chars().take(32).collect::<String>()
    );
}

#[test]
fn exe_stem_display_handles_multibyte_utf8_without_panicking() {
    assert_eq!(exe_stem_display("测试", "fallback"), "测试");
    assert_eq!(exe_stem_display("测试程序", "fallback"), "测试程序");
    assert_eq!(exe_stem_display("测试.a", "fallback"), "测试.a");
    assert_eq!(exe_stem_display("测试.EXE", "fallback"), "测试");
    assert_eq!(exe_stem_display("  MyApp.exe  ", "fallback"), "MyApp");
    assert_eq!(exe_stem_display(".exe", "fallback"), ".exe");
    assert_eq!(exe_stem_display("   ", "fallback"), "fallback");
}
