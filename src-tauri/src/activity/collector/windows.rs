use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::size_of;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession, GlobalSystemMediaTransportControlsSessionManager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM};
use windows::Win32::Storage::FileSystem::{
    GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible,
};
use windows::core::{BOOL, PCWSTR, PWSTR};

use super::{
    ProcessMetadata, RunningProcess, SmtcTrack, WindowInfo, is_ignored_stem, is_ignored_window,
};
use crate::activity::music::MusicPlayer;

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct CollectorCtx {
    by_pid: HashMap<u32, RunningProcess>,
}

fn snapshot_processes() -> HashMap<u32, RunningProcess> {
    let mut by_pid = HashMap::new();
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return by_pid;
    };
    let _guard = HandleGuard(snap);
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).unwrap_or(0),
        ..Default::default()
    };
    if unsafe { Process32FirstW(snap, &raw mut entry) }.is_err() {
        return by_pid;
    }
    loop {
        let pid = entry.th32ProcessID;
        if pid != 0 {
            let nul = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            let exe_name = String::from_utf16_lossy(&entry.szExeFile[..nul])
                .trim()
                .to_owned();
            let exe_lower = exe_name.to_ascii_lowercase();
            let stem_lower = exe_lower
                .strip_suffix(".exe")
                .unwrap_or(&exe_lower)
                .trim()
                .to_owned();
            if !is_ignored_stem(&stem_lower) {
                by_pid.insert(
                    pid,
                    RunningProcess {
                        pid,
                        exe_name,
                        exe_lower,
                        stem_lower,
                        windows: Vec::new(),
                        has_visible_window: false,
                        first_seen_ms: 0,
                    },
                );
            }
        }
        if unsafe { Process32NextW(snap, &raw mut entry) }.is_err() {
            break;
        }
    }
    by_pid
}

unsafe extern "system" fn enum_cb(hwnd: HWND, data: LPARAM) -> BOOL {
    let ctx = unsafe { &mut *(data.0 as *mut CollectorCtx) };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    if pid == 0 {
        return BOOL(1);
    }
    let Some(proc_entry) = ctx.by_pid.get_mut(&pid) else {
        return BOOL(1);
    };
    let visible = unsafe { IsWindowVisible(hwnd) }.as_bool();
    let is_music = MusicPlayer::from_process_stem(&proc_entry.stem_lower).is_some();
    if !visible && !is_music {
        return BOOL(1);
    }
    let mut class_buf = [0u16; 256];
    let cn = unsafe { GetClassNameW(hwnd, &mut class_buf) };
    let class_name = if cn > 0 {
        String::from_utf16_lossy(&class_buf[..usize::try_from(cn).unwrap_or(0)])
    } else {
        String::new()
    };
    let title_len = unsafe { GetWindowTextLengthW(hwnd) };
    let raw_title = if title_len > 0 {
        let cap = usize::try_from(title_len).unwrap_or(0).min(1024);
        let mut title_buf = vec![0u16; cap + 1];
        let n = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
        if n > 0 {
            String::from_utf16_lossy(&title_buf[..usize::try_from(n).unwrap_or(0)])
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    if is_ignored_window(&raw_title, &class_name, visible) {
        return BOOL(1);
    }
    if raw_title.trim().is_empty() && class_name.trim().is_empty() {
        return BOOL(1);
    }
    if visible {
        proc_entry.has_visible_window = true;
    }
    let title = if is_music {
        raw_title
    } else {
        raw_title.trim().to_owned()
    };
    proc_entry.windows.push(WindowInfo {
        title,
        class_name,
        visible,
    });
    BOOL(1)
}

pub(super) fn collect_processes() -> Vec<RunningProcess> {
    let mut ctx = CollectorCtx {
        by_pid: snapshot_processes(),
    };
    if !ctx.by_pid.is_empty() {
        let _ = unsafe { EnumWindows(Some(enum_cb), LPARAM((&raw mut ctx) as isize)) };
    }
    ctx.by_pid.into_values().collect()
}

fn query_image_path(pid: u32) -> Option<Vec<u16>> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let _guard = HandleGuard(handle);
    let mut buf = vec![0u16; 1024];
    let mut len = u32::try_from(buf.len()).unwrap_or(1024);
    unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &raw mut len,
        )
    }
    .ok()?;
    let used = usize::try_from(len).ok()?;
    if used == 0 || used >= buf.len() {
        return None;
    }
    buf.truncate(used);
    buf.push(0);
    Some(buf)
}

fn ver_query_bytes(info: &[u8], ptr: *const c_void, byte_len: usize) -> Option<&[u8]> {
    if ptr.is_null() || byte_len == 0 {
        return None;
    }
    let range = info.as_ptr_range();
    let start = range.start.addr();
    let end = range.end.addr();
    let addr = ptr.addr();
    if addr < start || addr >= end {
        return None;
    }
    let offset = addr - start;
    let stop = offset.checked_add(byte_len)?;
    info.get(offset..stop)
}

fn decode_utf16_bytes(bytes: &[u8]) -> Option<String> {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_ne_bytes(c))
        .take_while(|&u| u != 0)
        .collect();
    let text = String::from_utf16_lossy(&units).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn decode_translation_bytes(bytes: &[u8], out: &mut Vec<(u16, u16)>) {
    for &chunk in bytes.as_chunks::<4>().0 {
        let lang = u16::from_ne_bytes([chunk[0], chunk[1]]);
        let cp = u16::from_ne_bytes([chunk[2], chunk[3]]);
        if !out.contains(&(lang, cp)) {
            out.push((lang, cp));
        }
    }
}

fn query_version_string(info: &[u8], lang: u16, codepage: u16, field: &str) -> Option<String> {
    let sub: Vec<u16> = format!("\\StringFileInfo\\{lang:04x}{codepage:04x}\\{field}\0")
        .encode_utf16()
        .collect();
    let mut ptr: *mut c_void = std::ptr::null_mut();
    let mut len = 0u32;
    let ok = unsafe {
        VerQueryValueW(
            info.as_ptr().cast(),
            PCWSTR(sub.as_ptr()),
            &raw mut ptr,
            &raw mut len,
        )
    };
    if !ok.as_bool() {
        return None;
    }
    let byte_len = usize::try_from(len).ok()?.checked_mul(2)?;
    let bytes = ver_query_bytes(info, ptr.cast_const(), byte_len)?;
    decode_utf16_bytes(bytes)
}

fn query_translations(info: &[u8]) -> Vec<(u16, u16)> {
    let mut out = Vec::new();
    let sub: Vec<u16> = "\\VarFileInfo\\Translation\0".encode_utf16().collect();
    let mut ptr: *mut c_void = std::ptr::null_mut();
    let mut len = 0u32;
    let ok = unsafe {
        VerQueryValueW(
            info.as_ptr().cast(),
            PCWSTR(sub.as_ptr()),
            &raw mut ptr,
            &raw mut len,
        )
    };
    if ok.as_bool()
        && let Ok(byte_len) = usize::try_from(len)
        && let Some(bytes) = ver_query_bytes(info, ptr.cast_const(), byte_len)
    {
        decode_translation_bytes(bytes, &mut out);
    }
    for fallback in [(0x0804, 0x04b0), (0x0409, 0x04b0), (0x0409, 0x04e4)] {
        if !out.contains(&fallback) {
            out.push(fallback);
        }
    }
    out
}

pub(super) fn query_process_metadata(pid: u32) -> ProcessMetadata {
    let Some(path_wide) = query_image_path(pid) else {
        return ProcessMetadata::default();
    };
    let size = unsafe { GetFileVersionInfoSizeW(PCWSTR(path_wide.as_ptr()), None) };
    if size == 0 {
        return ProcessMetadata::default();
    }
    let mut info = vec![0u8; size as usize];
    if unsafe {
        GetFileVersionInfoW(
            PCWSTR(path_wide.as_ptr()),
            None,
            size,
            info.as_mut_ptr().cast(),
        )
    }
    .is_err()
    {
        return ProcessMetadata::default();
    }
    let translations = query_translations(&info);
    let mut meta = ProcessMetadata::default();
    for (lang, cp) in translations {
        if meta.file_description.is_none() {
            meta.file_description = query_version_string(&info, lang, cp, "FileDescription");
        }
        if meta.product_name.is_none() {
            meta.product_name = query_version_string(&info, lang, cp, "ProductName");
        }
        if meta.file_description.is_some() && meta.product_name.is_some() {
            break;
        }
    }
    meta
}

const SMTC_TOTAL_TIMEOUT: Duration = Duration::from_secs(3);

macro_rules! wait_async_op {
    ($op:expr, $deadline:expr) => {{
        let rem = $deadline.saturating_duration_since(Instant::now());
        if rem.is_zero() {
            let _ = $op.Cancel();
            None
        } else {
            let (tx, rx) = mpsc::sync_channel(1);
            if $op
                .when(move |res| {
                    let _ = tx.send(res);
                })
                .is_err()
            {
                None
            } else {
                match rx.recv_timeout(rem) {
                    Ok(Ok(val)) => Some(val),
                    Ok(Err(_)) => None,
                    Err(_) => {
                        let _ = $op.Cancel();
                        None
                    }
                }
            }
        }
    }};
}

struct ComGuard(bool);

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn inspect_session(
    session: &GlobalSystemMediaTransportControlsSession,
    seen_aumids: &mut HashSet<String>,
    deadline: Instant,
) -> Option<SmtcTrack> {
    if deadline.saturating_duration_since(Instant::now()).is_zero() {
        return None;
    }
    let playback = session.GetPlaybackInfo().ok()?;
    if playback.PlaybackStatus().ok()?
        != GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing
    {
        return None;
    }
    let aumid = session.SourceAppUserModelId().ok()?.to_string();
    if !seen_aumids.insert(aumid.to_ascii_lowercase()) {
        return None;
    }
    MusicPlayer::from_smtc_aumid(&aumid)?;
    let props_op = session.TryGetMediaPropertiesAsync().ok()?;
    let props = wait_async_op!(props_op, deadline)?;
    let title = props.Title().ok()?.to_string().trim().to_owned();
    if title.is_empty() {
        return None;
    }
    let artist = props
        .Artist()
        .ok()
        .map(|s| s.to_string().trim().to_owned())
        .unwrap_or_default();
    Some(SmtcTrack {
        aumid,
        title,
        artist,
    })
}

pub(super) fn query_smtc_playing() -> Option<SmtcTrack> {
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let _guard = ComGuard(hr.is_ok());

    let deadline = Instant::now() + SMTC_TOTAL_TIMEOUT;
    let mgr_op = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().ok()?;
    let manager = wait_async_op!(mgr_op, deadline)?;

    let mut seen_aumids = HashSet::new();
    if let Ok(cur) = manager.GetCurrentSession()
        && let Some(track) = inspect_session(&cur, &mut seen_aumids, deadline)
    {
        return Some(track);
    }
    if deadline.saturating_duration_since(Instant::now()).is_zero() {
        return None;
    }
    let sessions = manager.GetSessions().ok()?;
    for session in sessions {
        if deadline.saturating_duration_since(Instant::now()).is_zero() {
            break;
        }
        if let Some(track) = inspect_session(&session, &mut seen_aumids, deadline) {
            return Some(track);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ver_query_bytes_rejects_out_of_bounds_and_handles_unaligned_utf16() {
        let mut buf = vec![0xAAu8];
        for unit in "测试App\0ignored".encode_utf16() {
            buf.extend_from_slice(&unit.to_ne_bytes());
        }
        let unaligned_ptr = unsafe { buf.as_ptr().add(1) }.cast::<c_void>();
        let bytes = ver_query_bytes(&buf, unaligned_ptr, buf.len() - 1).unwrap();
        assert_eq!(decode_utf16_bytes(bytes).as_deref(), Some("测试App"));

        assert!(ver_query_bytes(&buf, std::ptr::null(), 2).is_none());
        assert!(ver_query_bytes(&buf, unaligned_ptr, 0).is_none());
        assert!(ver_query_bytes(&buf, unaligned_ptr, buf.len()).is_none());
        assert!(ver_query_bytes(&buf, unaligned_ptr, usize::MAX).is_none());
        let outside = unsafe { buf.as_ptr().add(buf.len()) }.cast::<c_void>();
        assert!(ver_query_bytes(&buf, outside, 1).is_none());

        let mut trans_buf = vec![0x55u8];
        trans_buf.extend_from_slice(&0x0804u16.to_ne_bytes());
        trans_buf.extend_from_slice(&0x04b0u16.to_ne_bytes());
        trans_buf.extend_from_slice(&0x0804u16.to_ne_bytes());
        trans_buf.extend_from_slice(&0x04b0u16.to_ne_bytes());
        trans_buf.extend_from_slice(&[0xFF]);
        let trans_ptr = unsafe { trans_buf.as_ptr().add(1) }.cast::<c_void>();
        let trans_bytes = ver_query_bytes(&trans_buf, trans_ptr, trans_buf.len() - 1).unwrap();
        let mut pairs = Vec::new();
        decode_translation_bytes(trans_bytes, &mut pairs);
        assert_eq!(pairs, vec![(0x0804, 0x04b0)]);
    }
}
