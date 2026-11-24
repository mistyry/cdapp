use std::ffi::CStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

use cdapp_rtc_bridge::RawSource;
use cdapp_rtc_bridge::volc::ffi;

use super::{BridgeError, Source, SourceKind, check, cstr, int, text};

#[allow(clippy::missing_errors_doc)]
pub fn start() -> Result<(), BridgeError> {
    check(unsafe { ffi::volc_start() }, 0)
}

pub fn stop() {
    unsafe { ffi::volc_stop() }
}

#[allow(clippy::missing_errors_doc)]
pub fn load(dir: &Path) -> Result<(), BridgeError> {
    let wide: Vec<u16> = dir.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut win32 = 0u32;
    let rc = unsafe { ffi::volc_load(wide.as_ptr(), &raw mut win32) };
    check(rc, win32.cast_signed())
}

#[must_use]
pub fn version() -> String {
    unsafe { CStr::from_ptr(ffi::volc_version()) }
        .to_string_lossy()
        .into_owned()
}

#[allow(clippy::missing_errors_doc)]
pub fn log(dir: &Path) -> Result<(), BridgeError> {
    let s = cstr(&dir.to_string_lossy())?;
    check(unsafe { ffi::volc_log(s.as_ptr()) }, 0)
}

#[allow(clippy::missing_errors_doc)]
pub fn sources() -> Result<Vec<Source>, BridgeError> {
    let mut cap = 64usize;
    loop {
        let mut buf: Vec<RawSource> = Vec::with_capacity(cap);
        let total =
            unsafe { ffi::volc_sources(buf.as_mut_ptr(), i32::try_from(cap).unwrap_or(i32::MAX)) };
        if total < 0 {
            return Err(check(total, 0).unwrap_err());
        }
        let total = total.cast_unsigned() as usize;
        if total > cap {
            cap = total;
            continue;
        }
        unsafe { buf.set_len(total) };
        return Ok(buf
            .iter()
            .filter_map(|r| {
                let kind = match r.kind {
                    1 => SourceKind::Window,
                    2 => SourceKind::Screen,
                    _ => return None,
                };
                Some(Source {
                    kind,
                    id: r.id,
                    pid: r.pid.cast_unsigned(),
                    primary: r.primary != 0,
                    width: r.width.max(0).cast_unsigned(),
                    height: r.height.max(0).cast_unsigned(),
                    name: text(&r.name),
                    application: text(&r.application),
                })
            })
            .collect());
    }
}

#[allow(clippy::missing_errors_doc)]
pub fn thumbnail(
    kind: SourceKind,
    id: u64,
    max: (u32, u32),
) -> Result<(u32, u32, Vec<u8>), BridgeError> {
    let (mw, mh) = (int(max.0), int(max.1));
    let mut buf = vec![0u8; max.0 as usize * max.1 as usize * 4];
    let (mut w, mut h) = (0i32, 0i32);
    let rc = unsafe {
        ffi::volc_thumbnail(
            kind.raw(),
            id,
            mw,
            mh,
            buf.as_mut_ptr(),
            &raw mut w,
            &raw mut h,
        )
    };
    check(rc, 0)?;
    let (w, h) = (w.cast_unsigned(), h.cast_unsigned());
    buf.truncate(w as usize * h as usize * 4);
    Ok((w, h, buf))
}

#[allow(clippy::missing_errors_doc)]
pub fn preview_open() -> Result<(), BridgeError> {
    check(unsafe { ffi::volc_preview_open() }, 0)
}

pub fn preview_close() {
    unsafe { ffi::volc_preview_close() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "需要 SDK 运行文件"]
    fn loads_real_sdk_and_lists_sources() {
        let dir = std::env::var_os("CDAPP_VOLC_BIN").expect("CDAPP_VOLC_BIN");
        start().unwrap();
        load(Path::new(&dir)).unwrap();
        assert!(version().starts_with("3.58"));
        let list = sources().unwrap();
        assert!(
            list.iter()
                .any(|s| s.kind == SourceKind::Screen && s.primary)
        );
        for s in list.iter().filter(|s| s.kind == SourceKind::Screen) {
            println!("{} {}x{} primary={}", s.name, s.width, s.height, s.primary);
        }
        stop();
    }
}
