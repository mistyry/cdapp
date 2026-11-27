#[cfg(test)]
mod tests;
#[cfg(windows)]
mod windows;

use std::collections::{HashMap, HashSet};
use std::hash::BuildHasher;

use super::custom::{MAX_DISPLAY_NAME_CHARS, RunningAppCandidate};
use super::music::{DetectedMusic, MusicPlayer, merge_with_smtc, parse_music_from_window_titles};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowInfo {
    pub title: String,
    pub class_name: String,
    pub visible: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunningProcess {
    pub pid: u32,
    pub exe_name: String,
    pub exe_lower: String,
    pub stem_lower: String,
    pub windows: Vec<WindowInfo>,
    pub has_visible_window: bool,
    pub first_seen_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmtcTrack {
    pub aumid: String,
    pub title: String,
    pub artist: String,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SystemSnapshot {
    pub processes: Vec<RunningProcess>,
    pub music: Option<DetectedMusic>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct ProcessMetadata {
    pub file_description: Option<String>,
    pub product_name: Option<String>,
}

const IGNORED_WINDOW_CLASSES: &[&str] = &[
    "IME",
    "MSCTFIME UI",
    "GDI+ Hook Window Class",
    "OleMainThreadWndClass",
    "CicMarshalWndClass",
    "CiceroUIWndFrame",
    "tooltips_class32",
    "MSO_BORDEREFFECT_WINDOW_CLASS",
    "NetBroadcastEventWindow",
    "Shell_TrayWnd",
    "Progman",
    "WorkerW",
    "EdgeUiInputTopWndClass",
    "ApplicationManager_ImmersiveShellWindow",
];

const IGNORED_WINDOW_TITLE_EXACT: &[&str] = &[
    "Default IME",
    "MSCTFIME UI",
    "OleMainThreadWndName",
    "CiceroUIWndFrame",
    "AngleHiddenWindow",
    "MCI command handling window",
];

const IGNORED_WINDOW_TITLE_PREFIXES: &[&str] = &[
    "GDI+ Window",
    "MCI command handling window",
    "NetBroadcastEventWindow",
    "CiceroUIWndFrame",
    "OleMainThreadWndName",
    "MSCTFIME",
    "Default IME",
];

const IGNORED_STEMS: &[&str] = &[
    "svchost",
    "applicationframehost",
    "explorer",
    "kaiheila",
    "kook",
    "oopz",
    "cdapp",
    "windowsinternal.composableshell.experiences.textinput.inputapp",
    "calculator",
    "shellexperiencehost",
    "cmd",
    "conhost",
    "powershell",
    "dllhost",
    "chsime",
    "dwm",
    "sihost",
    "ctfmon",
    "taskhostw",
    "runtimebroker",
    "systemsettings",
    "searchhost",
    "textinputhost",
    "startmenuexperiencehost",
    "lockapp",
    "unitycrashhandler64",
    "unitycrashhandler32",
    "crashreporter",
    "crashpad_handler",
    "codcrashhandler",
    "vanguardcrashhandler",
    "lorcrashhandler64",
];

const GENERIC_PE_NAMES: &[&str] = &[
    "electron",
    "python",
    "java",
    "javaw",
    "node",
    "node.js",
    "windows host process (rundll32)",
    "host process for windows services",
    "microsoft® windows® operating system",
    "windows operating system",
    "application",
];

#[must_use]
pub fn is_ignored_window(title: &str, class_name: &str, visible: bool) -> bool {
    let t = title.trim();
    let c = class_name.trim();
    if !c.is_empty()
        && IGNORED_WINDOW_CLASSES
            .iter()
            .any(|ignored| c.eq_ignore_ascii_case(ignored))
    {
        return true;
    }
    if !t.is_empty()
        && IGNORED_WINDOW_TITLE_EXACT
            .iter()
            .any(|ignored| t.eq_ignore_ascii_case(ignored))
    {
        return true;
    }
    if !visible
        && !t.is_empty()
        && IGNORED_WINDOW_TITLE_PREFIXES.iter().any(|prefix| {
            t.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        })
    {
        return true;
    }
    false
}

#[must_use]
pub(super) fn is_ignored_stem(stem_lower: &str) -> bool {
    stem_lower.is_empty() || IGNORED_STEMS.contains(&stem_lower)
}

pub fn collect_snapshot<S: BuildHasher>(
    first_seen: &mut HashMap<String, i64, S>,
    detect_game: bool,
    detect_music: bool,
) -> SystemSnapshot {
    if !detect_game && !detect_music {
        first_seen.clear();
        return SystemSnapshot::default();
    }
    let processes = enumerate_processes(first_seen);
    let music = if detect_music {
        let win_music = parse_music_from_window_titles(&processes);
        let need_smtc = win_music.as_ref().is_none_or(|m| m.artist.is_empty());
        let smtc = if need_smtc {
            query_smtc_playing()
        } else {
            None
        };
        merge_with_smtc(win_music, smtc.as_ref())
    } else {
        None
    };
    SystemSnapshot { processes, music }
}

#[must_use]
pub fn collect_visible_stems() -> HashSet<String> {
    collect_raw_processes()
        .into_iter()
        .filter(|p| p.has_visible_window)
        .map(|p| p.stem_lower)
        .collect()
}

pub fn collect_running_candidates<F>(official_name_fn: F) -> Vec<RunningAppCandidate>
where
    F: Fn(&RunningProcess) -> Option<String>,
{
    let procs = collect_raw_processes();
    build_running_candidates(procs, official_name_fn, read_process_metadata)
}

fn sanitize_suggested_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return None;
    }
    let truncated: String = trimmed.chars().take(MAX_DISPLAY_NAME_CHARS).collect();
    let final_str = truncated.trim();
    (!final_str.is_empty()).then(|| final_str.to_owned())
}

fn is_generic_pe_name(name: &str, exe_name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    low.is_empty()
        || low.eq_ignore_ascii_case(exe_name.trim())
        || GENERIC_PE_NAMES.contains(&low.as_str())
}

fn first_visible_window_title(proc_info: &RunningProcess) -> Option<&str> {
    proc_info.windows.iter().find_map(|w| {
        if !w.visible {
            return None;
        }
        let title = w.title.trim();
        if title.is_empty() || is_ignored_window(title, &w.class_name, true) {
            return None;
        }
        Some(title)
    })
}

fn exe_stem_display(exe_name: &str, fallback_stem: &str) -> String {
    let trimmed = exe_name.trim();
    if trimmed.len() >= 4 && trimmed.as_bytes()[trimmed.len() - 4..].eq_ignore_ascii_case(b".exe") {
        let stem = trimmed[..trimmed.len() - 4].trim();
        if !stem.is_empty() {
            return stem.to_owned();
        }
    }
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    fallback_stem.to_owned()
}

pub(super) fn build_running_candidates<F, M>(
    mut procs: Vec<RunningProcess>,
    official_name_fn: F,
    metadata_fn: M,
) -> Vec<RunningAppCandidate>
where
    F: Fn(&RunningProcess) -> Option<String>,
    M: Fn(u32) -> ProcessMetadata,
{
    procs.sort_by_key(|p| p.pid);
    let mut picked: HashMap<String, (RunningProcess, String)> = HashMap::new();
    for p in procs {
        if is_ignored_stem(&p.stem_lower) || MusicPlayer::from_process_stem(&p.stem_lower).is_some()
        {
            continue;
        }
        let Some(win_title) = first_visible_window_title(&p).map(str::to_owned) else {
            continue;
        };
        picked.entry(p.stem_lower.clone()).or_insert((p, win_title));
    }

    let mut out = Vec::with_capacity(picked.len());
    for (stem_lower, (proc_info, window_title)) in picked {
        let official = official_name_fn(&proc_info).and_then(|s| sanitize_suggested_name(&s));
        let suggested_name = if let Some(name) = official {
            name
        } else {
            let meta = metadata_fn(proc_info.pid);
            let pe_desc = meta
                .file_description
                .as_deref()
                .and_then(sanitize_suggested_name)
                .filter(|s| !is_generic_pe_name(s, &proc_info.exe_name));
            let pe_prod = meta
                .product_name
                .as_deref()
                .and_then(sanitize_suggested_name)
                .filter(|s| !is_generic_pe_name(s, &proc_info.exe_name));
            pe_desc
                .or(pe_prod)
                .or_else(|| sanitize_suggested_name(&window_title))
                .unwrap_or_else(|| exe_stem_display(&proc_info.exe_name, &stem_lower))
        };
        let exe_name = if proc_info.exe_name.trim().is_empty() {
            proc_info.exe_lower.clone()
        } else {
            proc_info.exe_name
        };
        out.push(RunningAppCandidate {
            process_name: stem_lower,
            exe_name,
            suggested_name,
            window_title,
        });
    }
    out.sort_by(|a, b| {
        a.suggested_name
            .to_ascii_lowercase()
            .cmp(&b.suggested_name.to_ascii_lowercase())
            .then_with(|| a.process_name.cmp(&b.process_name))
    });
    out
}

#[cfg(windows)]
fn now_ms() -> i64 {
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    i64::try_from(ms).unwrap_or(i64::MAX)
}

#[cfg(windows)]
fn collect_raw_processes() -> Vec<RunningProcess> {
    windows::collect_processes()
}

#[cfg(not(windows))]
fn collect_raw_processes() -> Vec<RunningProcess> {
    Vec::new()
}

#[cfg(windows)]
fn read_process_metadata(pid: u32) -> ProcessMetadata {
    windows::query_process_metadata(pid)
}

#[cfg(not(windows))]
fn read_process_metadata(_pid: u32) -> ProcessMetadata {
    ProcessMetadata::default()
}

#[cfg(windows)]
fn enumerate_processes<S: BuildHasher>(
    first_seen: &mut HashMap<String, i64, S>,
) -> Vec<RunningProcess> {
    let mut list = windows::collect_processes();
    let now = now_ms();
    let mut active_stems = HashSet::new();
    list.sort_by_key(|p| p.pid);
    for p in &mut list {
        active_stems.insert(p.stem_lower.clone());
        let seen = *first_seen.entry(p.stem_lower.clone()).or_insert(now);
        p.first_seen_ms = seen;
    }
    first_seen.retain(|k, _| active_stems.contains(k));
    list
}

#[cfg(not(windows))]
fn enumerate_processes<S: BuildHasher>(
    first_seen: &mut HashMap<String, i64, S>,
) -> Vec<RunningProcess> {
    first_seen.clear();
    Vec::new()
}

#[cfg(windows)]
fn query_smtc_playing() -> Option<SmtcTrack> {
    windows::query_smtc_playing()
}

#[cfg(not(windows))]
fn query_smtc_playing() -> Option<SmtcTrack> {
    None
}
