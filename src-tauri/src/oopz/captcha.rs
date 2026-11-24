mod protocol;
mod state;
#[cfg(test)]
mod tests;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tokio::sync::oneshot;
use url::Url;

use self::protocol::{PROTOCOL, is_dark_theme};
pub(crate) use self::protocol::{navigation_allowed, parse_callback_url, protocol};
pub(crate) use self::state::CaptchaTicket;
pub use self::state::OopzCaptchaState;
use self::state::{Guard, WINDOW_LABEL, ensure_closed, schedule_destroy};
use crate::error::{AppError, AppResult};

const WINDOW_WIDTH: f64 = 420.0;
const WINDOW_HEIGHT: f64 = 420.0;

fn center_over_main(
    visible: bool,
    minimized: bool,
    scale: f64,
    pos: (i32, i32),
    size: (u32, u32),
    monitors: &[(i32, i32, i32, i32)],
) -> Option<(f64, f64)> {
    if !visible || minimized || !scale.is_finite() || scale <= 0.0 || size.0 == 0 || size.1 == 0 {
        return None;
    }
    let x = f64::from(pos.0) / scale + (f64::from(size.0) / scale - WINDOW_WIDTH) / 2.0;
    let y = f64::from(pos.1) / scale + (f64::from(size.1) / scale - WINDOW_HEIGHT) / 2.0;
    if !monitors.is_empty() {
        #[allow(clippy::cast_possible_truncation)]
        let (px, py, pw) = (
            (x * scale).round() as i32,
            (y * scale).round() as i32,
            (WINDOW_WIDTH * scale).round() as i32,
        );
        if !crate::window_state::reachable(px, py, pw, monitors) {
            return None;
        }
    }
    Some((x, y))
}

fn centered_position(app: &AppHandle) -> Option<(f64, f64)> {
    let main = app.get_webview_window("main")?;
    let visible = main.is_visible().unwrap_or(false);
    let minimized = main.is_minimized().unwrap_or(false);
    let scale = main.scale_factor().ok()?;
    let pos = main.outer_position().ok()?;
    let size = main.outer_size().ok()?;
    let monitors: Vec<_> = main
        .available_monitors()
        .unwrap_or_default()
        .into_iter()
        .map(|m| {
            (
                m.position().x,
                m.position().y,
                i32::try_from(m.size().width).unwrap_or(i32::MAX),
                i32::try_from(m.size().height).unwrap_or(i32::MAX),
            )
        })
        .collect();
    center_over_main(
        visible,
        minimized,
        scale,
        (pos.x, pos.y),
        (size.width, size.height),
        &monitors,
    )
}

fn captcha_window_builder<'a>(
    app: &'a AppHandle,
    url: &Url,
    generation: u64,
) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let nav_app = app.clone();
    let builder =
        WebviewWindowBuilder::new(app, WINDOW_LABEL, WebviewUrl::CustomProtocol(url.clone()))
            .title("人机验证")
            .inner_size(WINDOW_WIDTH, WINDOW_HEIGHT)
            .resizable(false)
            .maximizable(false)
            .minimizable(false)
            .focused(true)
            .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
            .on_navigation(move |target| {
                if let Some(res) = parse_callback_url(target) {
                    let st = nav_app.state::<OopzCaptchaState>();
                    st.resolve(generation, res);
                    if st.is_current(generation) {
                        schedule_destroy(&nav_app, generation);
                    }
                    return false;
                }
                navigation_allowed(target)
            });

    if let Some((x, y)) = centered_position(app) {
        builder.position(x, y)
    } else {
        builder.center()
    }
}

pub(crate) async fn verify(app: &AppHandle, state: &OopzCaptchaState) -> AppResult<CaptchaTicket> {
    let _life = state.lifecycle.lock().await;
    ensure_closed(app, state).await?;
    let (tx, rx) = oneshot::channel();
    let generation = state.start(tx)?;

    let mut guard = Guard {
        app: app.clone(),
        generation,
        armed: true,
    };

    let dark = is_dark_theme(app, None);
    let url_str = format!(
        "{PROTOCOL}://localhost/?theme={}",
        if dark { "dark" } else { "light" }
    );
    let url: Url = url_str
        .parse()
        .map_err(|_| AppError::Other("验证页地址无效".into()))?;

    let builder = match app.get_webview_window("main") {
        Some(main) => match captcha_window_builder(app, &url, generation).parent(&main) {
            Ok(b) => b.skip_taskbar(true),
            Err(e) => {
                log::warn!("绑定人机验证父窗体失败，回退为独立窗口：{e}");
                captcha_window_builder(app, &url, generation)
            }
        },
        None => captcha_window_builder(app, &url, generation),
    };

    let window = builder
        .build()
        .map_err(|e| AppError::Other(format!("无法打开人机验证窗口：{e}")))?;

    let evt_app = app.clone();
    window.on_window_event(move |event| {
        if matches!(event, WindowEvent::Destroyed) {
            let st = evt_app.state::<OopzCaptchaState>();
            st.resolve(generation, Err(AppError::Cancelled));
            st.notify_closed();
        }
    });

    let res = rx.await.unwrap_or(Err(AppError::Cancelled));
    guard.armed = false;
    res
}
