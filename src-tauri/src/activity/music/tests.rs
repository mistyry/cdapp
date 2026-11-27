use super::*;
use crate::activity::collector::WindowInfo;

fn win(title: &str, class_name: &str, visible: bool) -> WindowInfo {
    WindowInfo {
        title: title.into(),
        class_name: class_name.into(),
        visible,
    }
}

fn proc_with_windows(stem: &str, windows: Vec<WindowInfo>, seen: i64) -> RunningProcess {
    let has_visible_window = windows.iter().any(|w| w.visible);
    RunningProcess {
        pid: 100,
        exe_name: format!("{stem}.exe"),
        exe_lower: format!("{stem}.exe"),
        stem_lower: stem.into(),
        windows,
        has_visible_window,
        first_seen_ms: seen,
    }
}

fn proc_with(stem: &str, titles: &[&str], seen: i64) -> RunningProcess {
    let windows = titles.iter().map(|t| win(t, "", true)).collect();
    proc_with_windows(stem, windows, seen)
}

#[test]
fn parses_cloudmusic_and_qqmusic_and_ignores_lyrics_windows() {
    let p = proc_with(
        "cloudmusic",
        &["夜曲 - 周杰伦", "桌面歌词", "网易云音乐"],
        1,
    );
    let got = parse_music_from_window_titles(&[p]).unwrap();
    assert_eq!(got.player, MusicPlayer::CloudMusic);
    assert_eq!(got.title, "夜曲");
    assert_eq!(got.artist, "周杰伦");

    let qq = proc_with(
        "qqmusic",
        &["精简模式-QQ音乐-稻香 - 周杰伦", "TXMenuWindow"],
        1,
    );
    let got = parse_music_from_window_titles(&[qq]).unwrap();
    assert_eq!(got.player, MusicPlayer::QqMusic);
    assert_eq!(got.title, "稻香");
    assert_eq!(got.artist, "周杰伦");
}

#[test]
fn visible_main_window_beats_hidden_and_system_windows_across_processes() {
    let p = proc_with_windows(
        "cloudmusic",
        vec![
            win("夜曲 - 周杰伦", "OrpheusBrowserHost", true),
            win("晴天 - 周杰伦", "AuxWindow", true),
            win(
                "GDI+ Window (cloudmusic.exe)",
                "GDI+ Hook Window Class",
                false,
            ),
            win("错歌 - 误报", "HiddenAux", false),
        ],
        1,
    );
    let got = parse_music_from_window_titles(&[p]).unwrap();
    assert_eq!(got.title, "夜曲");
    assert_eq!(got.artist, "周杰伦");

    let tray = proc_with_windows(
        "cloudmusic",
        vec![
            win("GDI+ Window (cloudmusic.exe)", "Custom", false),
            win("MCI command handling window", "Custom", false),
            win("花海 - 周杰伦", "OrpheusBrowserHost", false),
        ],
        1,
    );
    let got = parse_music_from_window_titles(&[tray]).unwrap();
    assert_eq!(got.title, "花海");
    assert_eq!(got.artist, "周杰伦");

    let earlier_hidden = proc_with_windows(
        "cloudmusic",
        vec![win("旧歌 - 旧歌手", "OrpheusBrowserHost", false)],
        1,
    );
    let mut later_visible = proc_with_windows(
        "spotify",
        vec![win("Vicetone - Walk Thru Fire", "Chrome_WidgetWin_1", true)],
        2,
    );
    later_visible.pid = 200;
    let got = parse_music_from_window_titles(&[earlier_hidden, later_visible]).unwrap();
    assert_eq!(got.player, MusicPlayer::Spotify);
    assert_eq!(got.title, "Walk Thru Fire");
    assert_eq!(got.artist, "Vicetone");
}

#[test]
fn parses_spotify_kugou_and_enforces_kuwo_suffix() {
    let sp = proc_with("spotify", &["Vicetone - Walk Thru Fire"], 1);
    let got = parse_music_from_window_titles(&[sp]).unwrap();
    assert_eq!(got.player, MusicPlayer::Spotify);
    assert_eq!(got.title, "Walk Thru Fire");
    assert_eq!(got.artist, "Vicetone");

    let sp_idle = proc_with("spotify", &["Spotify Premium"], 1);
    assert!(parse_music_from_window_titles(&[sp_idle]).is_none());

    for raw in [
        "周杰伦 - 烟花易冷 - 酷狗音乐",
        "易冷 - 酷狗音乐 周杰伦 - 烟花",
        "狗音乐 周杰伦 - 烟花易冷 - 酷",
    ] {
        let kg = proc_with("kugou", &[raw], 1);
        let got = parse_music_from_window_titles(&[kg]).unwrap();
        assert_eq!(got.player, MusicPlayer::Kugou);
        assert_eq!(got.title, "烟花易冷");
        assert_eq!(got.artist, "周杰伦");
    }

    let kw = proc_with("kwmusic", &["晴天-周杰伦-酷我音乐"], 1);
    let got = parse_music_from_window_titles(&[kw]).unwrap();
    assert_eq!(got.player, MusicPlayer::Kuwo);
    assert_eq!(got.title, "晴天");
    assert_eq!(got.artist, "周杰伦");

    let kw_space = proc_with("kwmusic", &["七里香-周杰伦 - 酷我音乐"], 1);
    let got = parse_music_from_window_titles(&[kw_space]).unwrap();
    assert_eq!(got.title, "七里香");
    assert_eq!(got.artist, "周杰伦");

    let kw_no_suffix = proc_with("kwmusic", &["Aux-Window"], 1);
    assert!(parse_music_from_window_titles(&[kw_no_suffix]).is_none());
}

#[test]
fn foobar_itunes_and_soda_ignore_idle_and_helper_windows() {
    for stem in ["sodamusic", "itunes", "foobar2000"] {
        let hidden = proc_with_windows(stem, vec![win("HiddenHelperWnd", "Aux", false)], 1);
        assert!(parse_music_from_window_titles(&[hidden]).is_none());
    }

    let soda_visible = proc_with_windows("sodamusic", vec![win("夜曲", "Main", true)], 1);
    let got = parse_music_from_window_titles(&[soda_visible]).unwrap();
    assert_eq!(got.title, "夜曲");
    assert_eq!(got.artist, "");

    for raw in ["foobar2000 v2.1.5", "Foobar2000 v1.6.16", "Preferences"] {
        let fb = proc_with_windows("foobar2000", vec![win(raw, "Main", true)], 1);
        assert!(parse_music_from_window_titles(&[fb]).is_none(), "{raw}");
    }

    let fb_suffix = proc_with_windows(
        "foobar2000",
        vec![win("夜曲 [foobar2000]", "Main", true)],
        1,
    );
    let got = parse_music_from_window_titles(&[fb_suffix]).unwrap();
    assert_eq!(got.title, "夜曲");
    assert_eq!(got.artist, "");

    let fb_hidden_sep = proc_with_windows(
        "foobar2000",
        vec![win("周杰伦 - 稻香 [foobar2000]", "Main", false)],
        1,
    );
    let got = parse_music_from_window_titles(&[fb_hidden_sep]).unwrap();
    assert_eq!(got.title, "稻香");
    assert_eq!(got.artist, "周杰伦");

    let itunes_plain = proc_with_windows("applemusic", vec![win("设置", "Main", true)], 1);
    assert!(parse_music_from_window_titles(&[itunes_plain]).is_none());

    let itunes_sep = proc_with_windows("itunes", vec![win("七里香 - 周杰伦", "Main", true)], 1);
    let got = parse_music_from_window_titles(&[itunes_sep]).unwrap();
    assert_eq!(got.player, MusicPlayer::Itunes);
    assert_eq!(got.title, "七里香");
    assert_eq!(got.artist, "周杰伦");
}

#[test]
fn soda_ignores_noise_titles_with_separator_and_keeps_valid_titles() {
    for raw in [
        "桌面歌词 - 汽水音乐",
        "汽水音乐 - 设置",
        "推荐歌单 - 汽水音乐",
        " - 周杰伦",
    ] {
        let p = proc_with_windows("sodamusic", vec![win(raw, "Main", true)], 1);
        assert!(parse_music_from_window_titles(&[p]).is_none(), "{raw}");
    }

    let with_sep = proc_with_windows("sodamusic", vec![win("夜曲 - 周杰伦", "Main", true)], 1);
    let got = parse_music_from_window_titles(&[with_sep]).unwrap();
    assert_eq!(got.player, MusicPlayer::Soda);
    assert_eq!(got.title, "夜曲");
    assert_eq!(got.artist, "周杰伦");

    let plain = proc_with_windows("sodamusic", vec![win("夜曲", "Main", true)], 1);
    let got = parse_music_from_window_titles(&[plain]).unwrap();
    assert_eq!(got.player, MusicPlayer::Soda);
    assert_eq!(got.title, "夜曲");
    assert_eq!(got.artist, "");
}

#[test]
fn smtc_overrides_weak_window_hit_for_any_known_player_and_ignores_browsers() {
    let soda = proc_with("sodamusic", &["不完整窗口标题"], 1);
    let win = parse_music_from_window_titles(&[soda]);
    let smtc = SmtcTrack {
        aumid: "SodaMusic.exe".into(),
        title: "夜曲".into(),
        artist: "周杰伦".into(),
    };
    let merged = merge_with_smtc(win, Some(&smtc)).unwrap();
    assert_eq!(merged.player, MusicPlayer::Soda);
    assert_eq!(merged.title, "夜曲");
    assert_eq!(merged.artist, "周杰伦");

    let other_player_smtc = SmtcTrack {
        aumid: "Spotify.exe".into(),
        title: "Walk Thru Fire".into(),
        artist: "Vicetone".into(),
    };
    let soda2 = proc_with("sodamusic", &["推荐页"], 1);
    let win2 = parse_music_from_window_titles(&[soda2]);
    let replaced = merge_with_smtc(win2, Some(&other_player_smtc)).unwrap();
    assert_eq!(replaced.player, MusicPlayer::Spotify);
    assert_eq!(replaced.title, "Walk Thru Fire");
    assert_eq!(replaced.artist, "Vicetone");

    let browser = SmtcTrack {
        aumid: "MSEdge".into(),
        title: "某个视频".into(),
        artist: "UP主".into(),
    };
    assert!(merge_with_smtc(None, Some(&browser)).is_none());

    let soda3 = proc_with("sodamusic", &["孤勇者"], 1);
    let win3 = parse_music_from_window_titles(&[soda3]);
    let kept = merge_with_smtc(win3, Some(&browser)).unwrap();
    assert_eq!(kept.player, MusicPlayer::Soda);
    assert_eq!(kept.title, "孤勇者");
    assert_eq!(kept.artist, "");

    let apple = SmtcTrack {
        aumid: "AppleInc.AppleMusicWin_nzyj5cx40ttqa!App".into(),
        title: "七里香".into(),
        artist: "周杰伦".into(),
    };
    let got = merge_with_smtc(None, Some(&apple)).unwrap();
    assert_eq!(got.player, MusicPlayer::Itunes);
    assert_eq!(got.player.kook_software(), Some("itunes"));
    assert_eq!(got.title, "七里香");
    assert_eq!(got.artist, "周杰伦");
}
