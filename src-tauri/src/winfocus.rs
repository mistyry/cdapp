use std::sync::OnceLock;

use tauri::{AppHandle, Manager, WebviewWindow};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
use windows::Win32::UI::WindowsAndMessaging::{
    WM_DWMCOMPOSITIONCHANGED, WM_ENTERSIZEMOVE, WM_EXITSIZEMOVE, WM_NCDESTROY, WM_SETTINGCHANGE,
    WM_THEMECHANGED,
};

const SUBCLASS_ID: usize = 0x6364_6170;
static APP: OnceLock<AppHandle> = OnceLock::new();

pub fn init(window: &WebviewWindow) {
    let _ = APP.set(window.app_handle().clone());
    let Ok(hwnd) = window.hwnd() else {
        return;
    };
    let ok = unsafe { SetWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID, 0) };
    if !ok.as_bool() {
        log::warn!("无法安装窗口子类");
    }
}

unsafe extern "system" fn subclass(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_ENTERSIZEMOVE => LRESULT(0),
            WM_EXITSIZEMOVE => {
                DefSubclassProc(hwnd, WM_ENTERSIZEMOVE, WPARAM(0), LPARAM(0));
                DefSubclassProc(hwnd, msg, wparam, lparam)
            }
            WM_SETTINGCHANGE | WM_DWMCOMPOSITIONCHANGED | WM_THEMECHANGED => {
                let res = DefSubclassProc(hwnd, msg, wparam, lparam);
                if let Some(app) = APP.get().cloned() {
                    tauri::async_runtime::spawn(async move {
                        crate::theme::sync_backdrop(&app);
                    });
                }
                res
            }
            WM_NCDESTROY => {
                let _ = RemoveWindowSubclass(hwnd, Some(subclass), SUBCLASS_ID);
                DefSubclassProc(hwnd, msg, wparam, lparam)
            }
            _ => DefSubclassProc(hwnd, msg, wparam, lparam),
        }
    }
}
