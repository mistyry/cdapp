#[cfg(test)]
mod tests;

use super::collector::{RunningProcess, SmtcTrack, is_ignored_window};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MusicPlayer {
    CloudMusic,
    QqMusic,
    Kugou,
    Kuwo,
    Soda,
    Spotify,
    Itunes,
    Foobar2000,
}

impl MusicPlayer {
    #[must_use]
    pub fn from_process_stem(stem_lower: &str) -> Option<Self> {
        let stem = stem_lower.strip_suffix(".exe").unwrap_or(stem_lower);
        match stem {
            "cloudmusic" => Some(Self::CloudMusic),
            "qqmusic" => Some(Self::QqMusic),
            "kugou" => Some(Self::Kugou),
            "kwmusic" | "kwservice" => Some(Self::Kuwo),
            "sodamusic" => Some(Self::Soda),
            "spotify" => Some(Self::Spotify),
            "itunes" | "applemusic" | "amplibraryagent" => Some(Self::Itunes),
            "foobar2000" => Some(Self::Foobar2000),
            _ => None,
        }
    }

    #[must_use]
    pub fn from_smtc_aumid(aumid: &str) -> Option<Self> {
        let low = aumid.to_ascii_lowercase();
        if low.contains("cloudmusic") {
            Some(Self::CloudMusic)
        } else if low.contains("qqmusic") {
            Some(Self::QqMusic)
        } else if low.contains("kugou") {
            Some(Self::Kugou)
        } else if low.contains("kwmusic") || low.contains("kuwo") {
            Some(Self::Kuwo)
        } else if low.contains("sodamusic") || low.contains("qishui") {
            Some(Self::Soda)
        } else if low.contains("spotify") {
            Some(Self::Spotify)
        } else if low.contains("applemusic") || low.contains("itunes") {
            Some(Self::Itunes)
        } else if low.contains("foobar2000") {
            Some(Self::Foobar2000)
        } else {
            None
        }
    }

    #[must_use]
    pub const fn kook_software(self) -> Option<&'static str> {
        match self {
            Self::CloudMusic => Some("cloudmusic"),
            Self::QqMusic => Some("qqmusic"),
            Self::Kugou => Some("kugou"),
            Self::Spotify => Some("spotify"),
            Self::Itunes => Some("itunes"),
            Self::Foobar2000 => Some("foobar2000"),
            Self::Kuwo | Self::Soda => None,
        }
    }

    #[must_use]
    pub const fn oopz_music_state(self) -> &'static str {
        match self {
            Self::CloudMusic => "网易云音乐",
            Self::QqMusic => "QQ音乐",
            Self::Kugou => "酷狗音乐",
            Self::Kuwo => "酷我音乐",
            Self::Soda => "汽水音乐",
            Self::Spotify => "Spotify",
            Self::Itunes => "Apple Music",
            Self::Foobar2000 => "foobar2000",
        }
    }

    #[must_use]
    const fn idle_window_titles(self) -> &'static [&'static str] {
        match self {
            Self::CloudMusic => &["网易云音乐"],
            Self::QqMusic => &["QQ音乐"],
            Self::Kugou => &["酷狗音乐"],
            Self::Kuwo => &["酷我音乐"],
            Self::Soda => &["汽水音乐"],
            Self::Spotify => &["Spotify", "Spotify Free", "Spotify Premium"],
            Self::Itunes => &["Apple Music", "iTunes"],
            Self::Foobar2000 => &["foobar2000"],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedMusic {
    pub player: MusicPlayer,
    pub title: String,
    pub artist: String,
}

const IGNORED_TITLES: &[&str] = &[
    "",
    "TXMenuWindow",
    "推荐歌单",
    "桌面歌词",
    "迷你播放器",
    "桌面歌词 - 酷狗音乐",
    "桌面歌词类型选择",
    "手机传歌",
    "信息",
    "消息中心",
    "传歌到设备",
    "FloatWnd2",
    "酷狗精简模式",
    "桌面歌词解锁",
    "QQMusicMVPlayer",
    "音量",
    "SuperSound音效",
    "调节播放速度",
    "切换品质",
    "播放队列",
    "已开始播放提示",
    "AngleHiddenWindow",
    "GDI+ Window",
    "Default IME",
    "MSCTFIME UI",
];

fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn is_ignored_title(player: MusicPlayer, title: &str) -> bool {
    let t = title.trim();
    t.is_empty() || IGNORED_TITLES.contains(&t) || player.idle_window_titles().contains(&t)
}

fn parse_kugou_title(raw: &str) -> Option<(String, String)> {
    let candidate = if let Some(prefix) = raw.trim().strip_suffix(" - 酷狗音乐") {
        prefix.to_owned()
    } else {
        let repeated = format!("{raw}{raw}{raw}");
        repeated.split(" - 酷狗音乐 ").nth(1)?.to_owned()
    };
    let (artist, song) = candidate.split_once(" - ")?;
    let song = song.trim();
    let artist = artist.trim();
    if song.is_empty() {
        return None;
    }
    Some((song.to_owned(), artist.to_owned()))
}

fn parse_player_window_title(
    player: MusicPlayer,
    raw_orig: &str,
    visible: bool,
) -> Option<(String, String)> {
    let raw = raw_orig.trim();
    if is_ignored_title(player, raw) {
        return None;
    }
    match player {
        MusicPlayer::CloudMusic | MusicPlayer::QqMusic => {
            let cleaned = raw.trim_start_matches("精简模式-QQ音乐-").trim();
            let (song, artist) = cleaned.split_once(" - ")?;
            let song = song.trim();
            let artist = artist.trim();
            if song.is_empty() || is_ignored_title(player, song) {
                return None;
            }
            Some((song.to_owned(), artist.to_owned()))
        }
        MusicPlayer::Spotify => {
            let (artist, song) = raw.split_once(" - ")?;
            let song = song.trim();
            let artist = artist.trim();
            if song.is_empty() {
                return None;
            }
            Some((song.to_owned(), artist.to_owned()))
        }
        MusicPlayer::Kugou => parse_kugou_title(raw_orig),
        MusicPlayer::Kuwo => {
            let cleaned = raw
                .strip_suffix(" - 酷我音乐")
                .or_else(|| raw.strip_suffix("-酷我音乐"))?
                .trim();
            let (song, artist) = cleaned.split_once('-')?;
            let song = song.trim();
            let artist = artist.trim();
            if song.is_empty() || is_ignored_title(player, song) {
                return None;
            }
            Some((song.to_owned(), artist.to_owned()))
        }
        MusicPlayer::Soda => {
            if let Some((song, artist)) = raw_orig.split_once(" - ") {
                let song = song.trim();
                let artist = artist.trim();
                if song.is_empty() || is_ignored_title(player, song) {
                    return None;
                }
                return Some((song.to_owned(), artist.to_owned()));
            }
            visible.then(|| (raw.to_owned(), String::new()))
        }
        MusicPlayer::Itunes => {
            let (song, artist) = raw.split_once(" - ")?;
            let song = song.trim();
            let artist = artist.trim();
            if song.is_empty() || is_ignored_title(player, song) {
                return None;
            }
            Some((song.to_owned(), artist.to_owned()))
        }
        MusicPlayer::Foobar2000 => {
            if starts_with_ignore_ascii_case(raw, "foobar2000") {
                return None;
            }
            let (cleaned, has_suffix) = if let Some(s) = raw
                .strip_suffix("[foobar2000]")
                .or_else(|| raw.strip_suffix(" - foobar2000"))
            {
                (s.trim(), true)
            } else {
                (raw, false)
            };
            if cleaned.is_empty()
                || is_ignored_title(player, cleaned)
                || starts_with_ignore_ascii_case(cleaned, "foobar2000")
            {
                return None;
            }
            if let Some((artist, song)) = cleaned.split_once(" - ") {
                let song = song.trim();
                if !song.is_empty() && !is_ignored_title(player, song) {
                    return Some((song.to_owned(), artist.trim().to_owned()));
                }
                return None;
            }
            (visible && has_suffix).then(|| (cleaned.to_owned(), String::new()))
        }
    }
}

#[must_use]
pub fn parse_music_from_window_titles(procs: &[RunningProcess]) -> Option<DetectedMusic> {
    let mut candidates: Vec<(MusicPlayer, &RunningProcess)> = procs
        .iter()
        .filter_map(|p| MusicPlayer::from_process_stem(&p.stem_lower).map(|pl| (pl, p)))
        .collect();
    candidates.sort_by_key(|(_, p)| (p.first_seen_ms, p.pid));

    for pass_visible in [true, false] {
        for &(player, proc_info) in &candidates {
            for win in proc_info
                .windows
                .iter()
                .filter(|w| w.visible == pass_visible)
            {
                if is_ignored_window(&win.title, &win.class_name, win.visible) {
                    continue;
                }
                if let Some((song, artist)) =
                    parse_player_window_title(player, &win.title, win.visible)
                {
                    return Some(DetectedMusic {
                        player,
                        title: song,
                        artist,
                    });
                }
            }
        }
    }
    None
}

#[must_use]
pub fn merge_with_smtc(
    window_music: Option<DetectedMusic>,
    smtc: Option<&SmtcTrack>,
) -> Option<DetectedMusic> {
    match (window_music, smtc) {
        (Some(win), Some(s)) => {
            let smtc_title = s.title.trim();
            let smtc_artist = s.artist.trim();
            if win.artist.is_empty()
                && let Some(smtc_player) = MusicPlayer::from_smtc_aumid(&s.aumid)
                && !smtc_title.is_empty()
            {
                return Some(DetectedMusic {
                    player: smtc_player,
                    title: smtc_title.to_owned(),
                    artist: smtc_artist.to_owned(),
                });
            }
            Some(win)
        }
        (Some(win), None) => Some(win),
        (None, Some(s)) => {
            let player = MusicPlayer::from_smtc_aumid(&s.aumid)?;
            let title = s.title.trim();
            if title.is_empty() {
                return None;
            }
            Some(DetectedMusic {
                player,
                title: title.to_owned(),
                artist: s.artist.trim().to_owned(),
            })
        }
        (None, None) => None,
    }
}
