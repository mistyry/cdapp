use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Theme};

use crate::error::{AppError, AppResult};
use crate::storage;

const FILE: &str = "theme.json";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Light,
    Dark,
    System,
}

impl Mode {
    fn native(self) -> Option<Theme> {
        match self {
            Self::Light => Some(Theme::Light),
            Self::Dark => Some(Theme::Dark),
            Self::System => None,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Preferences {
    mode: Mode,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Snapshot {
    pub mode: Mode,
    pub revision: u64,
    pub backdrop: bool,
}

#[cfg(windows)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum WindowsBackdropEffect {
    Active,
    Inactive,
}

#[cfg(windows)]
#[derive(Clone, Copy)]
struct WindowsBackdropProbe {
    dwm_enabled: bool,
    transparency_enabled: bool,
    high_contrast: bool,
    effect: WindowsBackdropEffect,
}

#[cfg(windows)]
impl WindowsBackdropProbe {
    const fn supported(self) -> bool {
        self.dwm_enabled
            && self.transparency_enabled
            && !self.high_contrast
            && matches!(self.effect, WindowsBackdropEffect::Active)
    }
}

#[cfg(windows)]
fn dwm_composition_enabled() -> bool {
    use windows::Win32::Graphics::Dwm::DwmIsCompositionEnabled;
    unsafe { DwmIsCompositionEnabled() }.is_ok_and(windows_core::BOOL::as_bool)
}

#[cfg(windows)]
fn windows_transparency_enabled() -> bool {
    use std::ffi::c_void;
    use windows::Win32::Foundation::ERROR_SUCCESS;
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};
    use windows::core::w;

    let mut data: u32 = 1;
    let mut size = u32::try_from(std::mem::size_of::<u32>()).unwrap_or(4);
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut data).cast::<c_void>()),
            Some(&raw mut size),
        )
    };
    if status == ERROR_SUCCESS {
        data != 0
    } else {
        true
    }
}

#[cfg(windows)]
fn windows_high_contrast() -> bool {
    use std::ffi::c_void;
    use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };

    let size = u32::try_from(std::mem::size_of::<HIGHCONTRASTW>()).unwrap_or(0);
    let mut hc = HIGHCONTRASTW {
        cbSize: size,
        ..Default::default()
    };
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            size,
            Some((&raw mut hc).cast::<c_void>()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    ok.is_ok() && hc.dwFlags.contains(HCF_HIGHCONTRASTON)
}

#[cfg(windows)]
fn window_has_native_backdrop(app: &AppHandle) -> bool {
    use std::ffi::c_void;
    use windows::Win32::Graphics::Dwm::{
        DWM_SYSTEMBACKDROP_TYPE, DWMSBT_MAINWINDOW, DWMSBT_TABBEDWINDOW, DWMSBT_TRANSIENTWINDOW,
        DWMWA_SYSTEMBACKDROP_TYPE, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute,
    };

    let Some(window) = app.get_webview_window("main") else {
        return false;
    };
    let Ok(hwnd) = window.hwnd() else {
        return false;
    };
    let mut backdrop_type = DWM_SYSTEMBACKDROP_TYPE(0);
    let type_size = u32::try_from(std::mem::size_of::<DWM_SYSTEMBACKDROP_TYPE>()).unwrap_or(4);
    if unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&raw mut backdrop_type).cast::<c_void>(),
            type_size,
        )
    }
    .is_ok()
    {
        return matches!(
            backdrop_type,
            DWMSBT_MAINWINDOW | DWMSBT_TRANSIENTWINDOW | DWMSBT_TABBEDWINDOW
        );
    }
    let mut mica_enabled: i32 = 0;
    let mica_size = u32::try_from(std::mem::size_of::<i32>()).unwrap_or(4);
    unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(1029),
            (&raw mut mica_enabled).cast::<c_void>(),
            mica_size,
        )
    }
    .is_ok()
        && mica_enabled != 0
}

#[cfg(windows)]
fn backdrop_available(app: &AppHandle) -> bool {
    WindowsBackdropProbe {
        dwm_enabled: dwm_composition_enabled(),
        transparency_enabled: windows_transparency_enabled(),
        high_contrast: windows_high_contrast(),
        effect: if window_has_native_backdrop(app) {
            WindowsBackdropEffect::Active
        } else {
            WindowsBackdropEffect::Inactive
        },
    }
    .supported()
}

#[cfg(target_os = "macos")]
const fn backdrop_available(_app: &AppHandle) -> bool {
    true
}

#[cfg(not(any(windows, target_os = "macos")))]
const fn backdrop_available(_app: &AppHandle) -> bool {
    false
}

fn parse(bytes: &[u8]) -> Mode {
    serde_json::from_slice::<Preferences>(bytes)
        .unwrap_or_default()
        .mode
}

pub fn init(app: &AppHandle) {
    let mode = storage::read_config(FILE).map_or_else(Mode::default, |bytes| parse(&bytes));
    let backdrop = backdrop_available(app);
    app.manage(Mutex::new(Snapshot {
        mode,
        revision: 0,
        backdrop,
    }));
    app.set_theme(mode.native());
}

pub fn current(app: &AppHandle) -> AppResult<Snapshot> {
    let backdrop = backdrop_available(app);
    let slot = app.state::<Mutex<Snapshot>>();
    let mut state = slot
        .lock()
        .map_err(|_| AppError::Other("主题设置不可用".into()))?;
    state.backdrop = backdrop;
    Ok(*state)
}

#[cfg(windows)]
pub fn sync_backdrop(app: &AppHandle) {
    let backdrop = backdrop_available(app);
    let changed = {
        let slot = app.state::<Mutex<Snapshot>>();
        let Ok(mut state) = slot.lock() else {
            return;
        };
        if state.backdrop == backdrop {
            None
        } else {
            state.backdrop = backdrop;
            state.revision = state.revision.wrapping_add(1);
            Some(*state)
        }
    };
    if let Some(snapshot) = changed
        && let Err(error) = app.emit("theme://changed", snapshot)
    {
        log::warn!("主题设置广播失败：{error}");
    }
}

pub fn set(app: &AppHandle, mode: Mode) -> AppResult<Snapshot> {
    let path =
        storage::config_file(FILE).ok_or_else(|| AppError::Other("数据目录不可用".into()))?;
    let bytes = storage::json_bytes(&serde_json::json!({ "mode": mode }))?;
    let backdrop = backdrop_available(app);
    let snapshot = {
        let state = app.state::<Mutex<Snapshot>>();
        let mut state = state
            .lock()
            .map_err(|_| AppError::Other("主题设置不可用".into()))?;
        storage::write(&path, &bytes)?;
        state.mode = mode;
        state.revision = state.revision.wrapping_add(1);
        state.backdrop = backdrop;
        *state
    };
    app.set_theme(mode.native());
    if let Err(error) = app.emit("theme://changed", snapshot) {
        log::warn!("主题设置广播失败：{error}");
    }
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_recovers_from_invalid_preferences() {
        for bytes in [
            b"{}".as_slice(),
            b"broken",
            br#"{"mode":"unknown"}"#,
            br#"{"mode":null}"#,
        ] {
            assert_eq!(parse(bytes), Mode::Light);
        }
        assert_eq!(parse(br#"{"mode":"dark"}"#), Mode::Dark);
        assert_eq!(parse(br#"{"v":1,"mode":"system"}"#), Mode::System);
    }

    #[test]
    fn modes_round_trip_with_version_and_native_system_is_unset() {
        for mode in [Mode::Light, Mode::Dark, Mode::System] {
            let bytes = storage::json_bytes(&serde_json::json!({ "mode": mode })).unwrap();
            assert_eq!(parse(&bytes), mode);
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["v"],
                1
            );
        }
        assert_eq!(Mode::Light.native(), Some(Theme::Light));
        assert_eq!(Mode::Dark.native(), Some(Theme::Dark));
        assert_eq!(Mode::System.native(), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_backdrop_requires_dwm_transparency_no_high_contrast_and_applied_effect() {
        let ok = WindowsBackdropProbe {
            dwm_enabled: true,
            transparency_enabled: true,
            high_contrast: false,
            effect: WindowsBackdropEffect::Active,
        };
        assert!(ok.supported());
        assert!(
            !WindowsBackdropProbe {
                dwm_enabled: false,
                ..ok
            }
            .supported()
        );
        assert!(
            !WindowsBackdropProbe {
                transparency_enabled: false,
                ..ok
            }
            .supported()
        );
        assert!(
            !WindowsBackdropProbe {
                high_contrast: true,
                ..ok
            }
            .supported()
        );
        assert!(
            !WindowsBackdropProbe {
                effect: WindowsBackdropEffect::Inactive,
                ..ok
            }
            .supported()
        );
    }
}
