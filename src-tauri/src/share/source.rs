use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC, CreateDCW,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC, GetDIBits, GetMonitorInfoW,
    HBITMAP, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW, ReleaseDC, SRCCOPY, STRETCH_HALFTONE,
    SelectObject, SetStretchBltMode, StretchBlt,
};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GWL_EXSTYLE, GetWindowLongW, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible, MONITORINFOF_PRIMARY, WS_EX_TOOLWINDOW,
};
use windows::core::BOOL;
use windows::core::PCWSTR;

use super::bridge::{Source, SourceKind, volc};

pub const THUMB_MAX: (u32, u32) = (480, 270);

#[must_use]
pub fn thumbnail(kind: SourceKind, id: u64) -> Option<String> {
    use base64::Engine;
    let (w, h, bgra) = volc::thumbnail(kind, id, THUMB_MAX).ok()?;
    let png = encode_png(w, h, &bgra)?;
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    ))
}

fn encode_png(w: u32, h: u32, bgra: &[u8]) -> Option<Vec<u8>> {
    let rgb: Vec<u8> = bgra
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[2], p[1], p[0]])
        .collect();
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().ok()?;
    writer.write_image_data(&rgb).ok()?;
    writer.finish().ok()?;
    Some(out)
}

#[must_use]
pub fn size(kind: SourceKind, id: u64) -> Option<(u32, u32)> {
    let prev = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let rect = match kind {
        SourceKind::Screen => monitor(id),
        SourceKind::Window => window(id),
    };
    if !prev.is_invalid() {
        unsafe { SetThreadDpiAwarenessContext(prev) };
    }
    let r = rect?;
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    (w > 0 && h > 0).then(|| (w.cast_unsigned(), h.cast_unsigned()))
}

#[must_use]
pub fn system_sources() -> Vec<Source> {
    let prev = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut out = Vec::new();
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitor_cb),
            LPARAM((&raw mut out) as isize),
        )
    };
    let _ = unsafe { EnumWindows(Some(enum_window_cb), LPARAM((&raw mut out) as isize)) };
    if !prev.is_invalid() {
        unsafe { SetThreadDpiAwarenessContext(prev) };
    }
    out
}

#[must_use]
pub fn system_thumbnail(kind: SourceKind, id: u64) -> Option<String> {
    use base64::Engine;
    let prev = unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let captured = capture_thumb(kind, id, THUMB_MAX);
    if !prev.is_invalid() {
        unsafe { SetThreadDpiAwarenessContext(prev) };
    }
    let (w, h, bgra) = captured?;
    let png = encode_png(w, h, &bgra)?;
    Some(format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png)
    ))
}

unsafe extern "system" fn enum_monitor_cb(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let out = unsafe { &mut *(data.0 as *mut Vec<Source>) };
    let mut mi = MONITORINFOEXW::default();
    mi.monitorInfo.cbSize = u32::try_from(std::mem::size_of::<MONITORINFOEXW>()).unwrap_or(0);
    if unsafe { GetMonitorInfoW(hmon, (&raw mut mi).cast()) }.as_bool() {
        let r = mi.monitorInfo.rcMonitor;
        let w = r.right - r.left;
        let h = r.bottom - r.top;
        if w > 0 && h > 0 {
            let end = mi
                .szDevice
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(mi.szDevice.len());
            let name = String::from_utf16_lossy(&mi.szDevice[..end]);
            out.push(Source {
                kind: SourceKind::Screen,
                id: hmon.0 as usize as u64,
                pid: 0,
                primary: (mi.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0,
                width: w.cast_unsigned(),
                height: h.cast_unsigned(),
                name: if name.is_empty() {
                    "显示器".into()
                } else {
                    name
                },
                application: String::new(),
            });
        }
    }
    BOOL(1)
}

unsafe extern "system" fn enum_window_cb(hwnd: HWND, data: LPARAM) -> BOOL {
    let out = unsafe { &mut *(data.0 as *mut Vec<Source>) };
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() || unsafe { IsIconic(hwnd) }.as_bool() {
        return BOOL(1);
    }
    let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) }.cast_unsigned();
    if (ex_style & WS_EX_TOOLWINDOW.0) != 0 {
        return BOOL(1);
    }
    let mut cloaked = 0u32;
    let _ = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            u32::try_from(std::mem::size_of::<u32>()).unwrap_or(0),
        )
    };
    if cloaked != 0 {
        return BOOL(1);
    }
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return BOOL(1);
    }
    let mut title_buf = vec![0u16; usize::try_from(len).unwrap_or(0) + 1];
    let n = unsafe { GetWindowTextW(hwnd, &mut title_buf) };
    if n <= 0 {
        return BOOL(1);
    }
    let name = String::from_utf16_lossy(&title_buf[..usize::try_from(n).unwrap_or(0)]);
    let mut r = RECT::default();
    if unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut r).cast(),
            u32::try_from(std::mem::size_of::<RECT>()).unwrap_or(0),
        )
    }
    .is_err()
    {
        return BOOL(1);
    }
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    if w <= 1 || h <= 1 {
        return BOOL(1);
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&raw mut pid)) };
    let application = process_name(pid).unwrap_or_default();
    out.push(Source {
        kind: SourceKind::Window,
        id: hwnd.0 as usize as u64,
        pid,
        primary: false,
        width: w.cast_unsigned(),
        height: h.cast_unsigned(),
        name,
        application,
    });
    BOOL(1)
}

fn process_name(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = vec![0u16; 512];
    let mut len = u32::try_from(buf.len()).unwrap_or(0);
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            windows::core::PWSTR(buf.as_mut_ptr()),
            &raw mut len,
        )
    }
    .is_ok();
    let _ = unsafe { CloseHandle(handle) };
    if !ok || len == 0 {
        return None;
    }
    let path = String::from_utf16_lossy(&buf[..usize::try_from(len).unwrap_or(0)]);
    std::path::Path::new(&path)
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
}

struct ScreenDc(HDC);
impl Drop for ScreenDc {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe { ReleaseDC(None, self.0) };
        }
    }
}

struct CreatedDc(HDC);
impl Drop for CreatedDc {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { DeleteDC(self.0) };
        }
    }
}

struct BitmapGuard(HBITMAP);
impl Drop for BitmapGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { DeleteObject(self.0.into()) };
        }
    }
}

#[derive(Clone, Copy)]
struct CaptureRect {
    x: i32,
    y: i32,
    sw: i32,
    sh: i32,
    dw: i32,
    dh: i32,
}

#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn scaled_dims(sw: i32, sh: i32, max: (u32, u32)) -> (i32, i32) {
    let scale_w = f64::from(max.0) / f64::from(sw);
    let scale_h = f64::from(max.1) / f64::from(sh);
    let scale = scale_w.min(scale_h).min(1.0);
    let dw = ((f64::from(sw) * scale).round() as i32).max(1);
    let dh = ((f64::from(sh) * scale).round() as i32).max(1);
    (dw, dh)
}

fn capture_thumb(kind: SourceKind, id: u64, max: (u32, u32)) -> Option<(u32, u32, Vec<u8>)> {
    let rect = match kind {
        SourceKind::Screen => monitor(id)?,
        SourceKind::Window => window(id)?,
    };
    let sw = rect.right - rect.left;
    let sh = rect.bottom - rect.top;
    if sw <= 0 || sh <= 0 {
        return None;
    }
    let (dw, dh) = scaled_dims(sw, sh, max);

    let (src_dc_raw, src_x, src_y) = match kind {
        SourceKind::Screen => {
            let mut mi = MONITORINFOEXW::default();
            mi.monitorInfo.cbSize =
                u32::try_from(std::mem::size_of::<MONITORINFOEXW>()).unwrap_or(0);
            if !unsafe { GetMonitorInfoW(HMONITOR(id as *mut _), (&raw mut mi).cast()) }.as_bool() {
                return None;
            }
            let hdc = unsafe {
                CreateDCW(
                    PCWSTR(mi.szDevice.as_ptr()),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    None,
                )
            };
            if !hdc.is_invalid() {
                return capture_from_dc(
                    hdc,
                    true,
                    CaptureRect {
                        x: 0,
                        y: 0,
                        sw,
                        sh,
                        dw,
                        dh,
                    },
                );
            }
            (unsafe { GetDC(None) }, rect.left, rect.top)
        }
        SourceKind::Window => (unsafe { GetDC(None) }, rect.left, rect.top),
    };
    if src_dc_raw.is_invalid() {
        return None;
    }
    let _screen_dc = ScreenDc(src_dc_raw);
    capture_from_dc(
        src_dc_raw,
        false,
        CaptureRect {
            x: src_x,
            y: src_y,
            sw,
            sh,
            dw,
            dh,
        },
    )
}

fn capture_from_dc(src_dc: HDC, delete_src: bool, r: CaptureRect) -> Option<(u32, u32, Vec<u8>)> {
    let _created = if delete_src {
        Some(CreatedDc(src_dc))
    } else {
        None
    };
    let mem_dc = unsafe { CreateCompatibleDC(Some(src_dc)) };
    if mem_dc.is_invalid() {
        return None;
    }
    let _mem = CreatedDc(mem_dc);
    let bmp = unsafe { CreateCompatibleBitmap(src_dc, r.dw, r.dh) };
    if bmp.is_invalid() {
        return None;
    }
    let _bmp = BitmapGuard(bmp);
    let old = unsafe { SelectObject(mem_dc, bmp.into()) };
    let _ = unsafe { SetStretchBltMode(mem_dc, STRETCH_HALFTONE) };
    let blt = unsafe {
        StretchBlt(
            mem_dc,
            0,
            0,
            r.dw,
            r.dh,
            Some(src_dc),
            r.x,
            r.y,
            r.sw,
            r.sh,
            SRCCOPY,
        )
    };
    unsafe { SelectObject(mem_dc, old) };
    if !blt.as_bool() {
        return None;
    }
    let mut bmi = BITMAPINFO::default();
    bmi.bmiHeader.biSize = u32::try_from(std::mem::size_of::<BITMAPINFOHEADER>()).unwrap_or(0);
    bmi.bmiHeader.biWidth = r.dw;
    bmi.bmiHeader.biHeight = -r.dh;
    bmi.bmiHeader.biPlanes = 1;
    bmi.bmiHeader.biBitCount = 32;
    bmi.bmiHeader.biCompression = BI_RGB.0;
    let mut buf = vec![0u8; usize::try_from(r.dw * r.dh * 4).unwrap_or(0)];
    let lines = unsafe {
        GetDIBits(
            mem_dc,
            bmp,
            0,
            r.dh.cast_unsigned(),
            Some(buf.as_mut_ptr().cast()),
            &raw mut bmi,
            DIB_RGB_COLORS,
        )
    };
    if lines == 0 {
        return None;
    }
    Some((r.dw.cast_unsigned(), r.dh.cast_unsigned(), buf))
}

fn monitor(id: u64) -> Option<RECT> {
    let mut mi = MONITORINFO {
        cbSize: u32::try_from(std::mem::size_of::<MONITORINFO>()).unwrap_or(0),
        ..Default::default()
    };
    let ok = unsafe { GetMonitorInfoW(HMONITOR(id as *mut _), &raw mut mi) };
    ok.as_bool().then_some(mi.rcMonitor)
}

fn window(id: u64) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe {
        DwmGetWindowAttribute(
            HWND(id as *mut _),
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut r).cast(),
            u32::try_from(std::mem::size_of::<RECT>()).unwrap_or(0),
        )
    }
    .ok()?;
    Some(r)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_source_is_none() {
        assert_eq!(size(SourceKind::Screen, 0), None);
        assert_eq!(size(SourceKind::Window, 0), None);
    }

    #[test]
    fn encodes_bgra_as_png() {
        let png = encode_png(2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let dec = png::Decoder::new(std::io::Cursor::new(png));
        let mut r = dec.read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        r.next_frame(&mut buf).unwrap();
        assert_eq!(&buf[..6], [0, 0, 255, 255, 0, 0]);
    }

    #[test]
    #[ignore = "需要 SDK 运行文件"]
    fn reads_monitor_sizes() {
        let dir = std::env::var_os("CDAPP_VOLC_BIN").expect("CDAPP_VOLC_BIN");
        volc::start().unwrap();
        volc::load(std::path::Path::new(&dir)).unwrap();
        for s in volc::sources()
            .unwrap()
            .into_iter()
            .filter(|s| s.kind == SourceKind::Screen && s.name.contains("DISPLAY"))
        {
            let got = size(s.kind, s.id);
            println!("{} SDK {}x{} 系统 {got:?}", s.name, s.width, s.height);
            assert_eq!(got, Some((s.width, s.height)), "{}", s.name);
            let (w, h, px) = volc::thumbnail(s.kind, s.id, THUMB_MAX).unwrap();
            println!("{} 缩略图 {w}x{h}", s.name);
            assert!(w <= THUMB_MAX.0 && h <= THUMB_MAX.1 && w > 0 && h > 0);
            assert!(px.iter().any(|&b| b > 16), "{} 缩略图全黑", s.name);
            assert!(
                thumbnail(s.kind, s.id)
                    .unwrap()
                    .starts_with("data:image/png;base64,")
            );
            if let Some(dir) = std::env::var_os("CDAPP_THUMB_DIR") {
                let name = s.name.trim_start_matches(['\\', '.']);
                let png = encode_png(w, h, &px).unwrap();
                std::fs::write(std::path::Path::new(&dir).join(format!("{name}.png")), png)
                    .unwrap();
            }
        }
        volc::stop();
    }

    #[test]
    #[ignore = "需要 SDK 运行文件与色带窗口"]
    fn thumbnail_colors_and_preview_timing() {
        let dir = std::env::var_os("CDAPP_VOLC_BIN").expect("CDAPP_VOLC_BIN");
        volc::start().unwrap();
        volc::load(std::path::Path::new(&dir)).unwrap();
        let t = std::time::Instant::now();
        let list = volc::sources().unwrap();
        println!(
            "临时引擎列源 {} 项，{} ms",
            list.len(),
            t.elapsed().as_millis()
        );
        let t = std::time::Instant::now();
        volc::preview_open().unwrap();
        println!("建预览引擎 {} ms", t.elapsed().as_millis());
        let t = std::time::Instant::now();
        let list = volc::sources().unwrap();
        println!(
            "预览引擎列源 {} 项，{} ms",
            list.len(),
            t.elapsed().as_millis()
        );
        let screen = list
            .iter()
            .find(|s| s.kind == SourceKind::Screen && s.primary)
            .unwrap();
        let start = std::time::Instant::now();
        let (w, h, px) = volc::thumbnail(screen.kind, screen.id, THUMB_MAX).unwrap();
        println!("主屏缩略图 {w}x{h}，{} ms", start.elapsed().as_millis());
        let expect: [(u32, [u8; 3]); 3] = [(1, [0, 0, 255]), (3, [0, 255, 0]), (5, [255, 0, 0])];
        for (sixth, want) in expect {
            let at = ((h / 2 * w + w * sixth / 6) * 4) as usize;
            assert_eq!(px[at..at + 3], want, "第 {sixth} 段色带");
        }
        let windows: Vec<_> = list
            .iter()
            .filter(|s| s.kind == SourceKind::Window)
            .collect();
        let t = std::time::Instant::now();
        let ok = windows
            .iter()
            .filter(|s| volc::thumbnail(s.kind, s.id, THUMB_MAX).is_ok())
            .count();
        println!(
            "窗口缩略图 {} 个，成功 {ok}，共 {} ms",
            windows.len(),
            t.elapsed().as_millis()
        );
        volc::preview_close();
        volc::stop();
    }
}
