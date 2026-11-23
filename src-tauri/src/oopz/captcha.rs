use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tokio::sync::{Notify, oneshot};
use url::Url;

use crate::error::{AppError, AppResult};

const PROTOCOL: &str = "oopz-captcha";
const WINDOW_LABEL: &str = "oopz-captcha";
const APP_ID: &str = "193162446";
const CALLBACK_HOST: &str = "void.oopz.vip";
const WINDOW_WIDTH: f64 = 420.0;
const WINDOW_HEIGHT: f64 = 420.0;
const CLOSE_WAIT: Duration = Duration::from_secs(2);
const ALLOWED_TENCENT_HOSTS: &[&str] = &[
    "turing.captcha.qcloud.com",
    "turing.captcha.gtimg.com",
    "captcha.gtimg.com",
    "ssl.captcha.qq.com",
];
const CAPTCHA_CSP: &str = "default-src 'self'; \
    script-src 'self' https://turing.captcha.qcloud.com https://turing.captcha.gtimg.com https://captcha.gtimg.com https://ssl.captcha.qq.com; \
    style-src 'self' 'unsafe-inline' https://turing.captcha.qcloud.com https://turing.captcha.gtimg.com https://captcha.gtimg.com https://ssl.captcha.qq.com; \
    img-src 'self' data: https://turing.captcha.qcloud.com https://turing.captcha.gtimg.com https://captcha.gtimg.com https://ssl.captcha.qq.com; \
    frame-src https://turing.captcha.qcloud.com https://turing.captcha.gtimg.com https://captcha.gtimg.com https://ssl.captcha.qq.com; \
    child-src https://turing.captcha.qcloud.com https://turing.captcha.gtimg.com https://captcha.gtimg.com https://ssl.captcha.qq.com; \
    connect-src 'self' https://turing.captcha.qcloud.com https://turing.captcha.gtimg.com https://captcha.gtimg.com https://ssl.captcha.qq.com; \
    object-src 'none'; \
    base-uri 'self'; \
    form-action 'none'";

const CAPTCHA_CSS: &str = r#":root {
  color-scheme: light;
  --bg: #f7f8fa;
  --text: rgba(46, 48, 58, 0.72);
  --track: rgba(69, 166, 247, 0.25);
  --brand: #45a6f7;
}
:root[data-theme="dark"] {
  color-scheme: dark;
  --bg: #171b22;
  --text: #b5c1d1;
  --track: rgba(121, 195, 255, 0.22);
  --brand: #79c3ff;
}
html, body {
  margin: 0;
  width: 100%;
  height: 100%;
  overflow: hidden;
  background: var(--bg);
  color: var(--text);
  font-family: "PingFang SC", "Microsoft YaHei New", "Microsoft Yahei", sans-serif;
}
.captcha-loading {
  position: fixed;
  inset: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 12px;
}
.captcha-loading.hidden {
  display: none;
}
.captcha-spinner {
  width: 28px;
  height: 28px;
  border-radius: 50%;
  border: 2.5px solid var(--track);
  border-top-color: var(--brand);
  animation: captcha-spin 0.85s linear infinite;
}
.captcha-loading-text {
  margin: 0;
  font-size: 14px;
  line-height: 20px;
}
@keyframes captcha-spin {
  to { transform: rotate(360deg); }
}
@media (prefers-reduced-motion: reduce) {
  .captcha-spinner { animation: none; }
}
"#;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CaptchaTicket {
    pub(crate) ticket: String,
    pub(crate) rand_str: String,
}

#[derive(Default)]
struct Inner {
    generation: u64,
    pending: Option<(u64, oneshot::Sender<AppResult<CaptchaTicket>>)>,
}

#[derive(Default)]
pub struct OopzCaptchaState {
    lifecycle: tokio::sync::Mutex<()>,
    inner: Mutex<Inner>,
    closed: Notify,
}

impl OopzCaptchaState {
    fn start(&self, tx: oneshot::Sender<AppResult<CaptchaTicket>>) -> AppResult<u64> {
        let mut inner = self
            .inner
            .lock()
            .map_err(|_| AppError::Other("人机验证状态锁损坏".into()))?;
        inner.generation = inner.generation.wrapping_add(1);
        let generation = inner.generation;
        if let Some((_, old)) = inner.pending.take() {
            let _ = old.send(Err(AppError::Cancelled));
        }
        inner.pending = Some((generation, tx));
        Ok(generation)
    }

    fn resolve(&self, generation: u64, result: AppResult<CaptchaTicket>) {
        if let Ok(mut inner) = self.inner.lock()
            && inner
                .pending
                .as_ref()
                .is_some_and(|(g, _)| *g == generation)
            && let Some((_, tx)) = inner.pending.take()
        {
            let _ = tx.send(result);
        }
    }

    fn is_current(&self, generation: u64) -> bool {
        self.inner
            .lock()
            .is_ok_and(|inner| inner.generation == generation)
    }

    fn notify_closed(&self) {
        self.closed.notify_waiters();
    }
}

fn schedule_destroy(app: &AppHandle, generation: u64) {
    let close_app = app.clone();
    let _ = app.run_on_main_thread(move || {
        if close_app.state::<OopzCaptchaState>().is_current(generation)
            && let Some(w) = close_app.get_webview_window(WINDOW_LABEL)
        {
            let _ = w.destroy();
        }
    });
}

struct Guard {
    app: AppHandle,
    generation: u64,
    armed: bool,
}

impl Drop for Guard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let state = self.app.state::<OopzCaptchaState>();
        state.resolve(self.generation, Err(AppError::Cancelled));
        if state.is_current(self.generation) {
            schedule_destroy(&self.app, self.generation);
        }
    }
}

pub(crate) fn protocol(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder.register_uri_scheme_protocol(PROTOCOL, |ctx, request| {
        let uri = request.uri();
        let dark = is_dark_theme(ctx.app_handle(), uri.query());
        serve_request(uri.path(), dark)
    })
}

fn serve_request(path: &str, dark: bool) -> tauri::http::Response<Vec<u8>> {
    match path {
        "" | "/" => tauri::http::Response::builder()
            .status(200)
            .header("Content-Type", "text/html; charset=utf-8")
            .header("Cache-Control", "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .header("Content-Security-Policy", CAPTCHA_CSP)
            .body(build_html(dark).into_bytes())
            .unwrap_or_default(),
        "/captcha.css" => tauri::http::Response::builder()
            .status(200)
            .header("Content-Type", "text/css; charset=utf-8")
            .header("Cache-Control", "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .body(CAPTCHA_CSS.as_bytes().to_vec())
            .unwrap_or_default(),
        "/captcha.js" => tauri::http::Response::builder()
            .status(200)
            .header("Content-Type", "application/javascript; charset=utf-8")
            .header("Cache-Control", "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .body(captcha_js().as_bytes().to_vec())
            .unwrap_or_default(),
        _ => tauri::http::Response::builder()
            .status(404)
            .body(Vec::new())
            .unwrap_or_default(),
    }
}

fn is_dark_theme(app: &AppHandle, query: Option<&str>) -> bool {
    if let Some(q) = query
        && let Some((_, v)) = url::form_urlencoded::parse(q.as_bytes()).find(|(k, _)| k == "theme")
    {
        return v == "dark";
    }
    match crate::theme::current(app).map(|s| s.mode) {
        Ok(crate::theme::Mode::Dark) => true,
        Ok(crate::theme::Mode::Light) => false,
        Ok(crate::theme::Mode::System) | Err(_) => app
            .get_webview_window("main")
            .and_then(|w| w.theme().ok())
            .is_some_and(|t| matches!(t, tauri::Theme::Dark)),
    }
}

fn build_html(dark: bool) -> String {
    let theme = if dark { "dark" } else { "light" };
    format!(
        r#"<!DOCTYPE html>
<html lang="zh-CN" data-theme="{theme}">
<head>
<meta charset="UTF-8">
<meta name="viewport" content="width=device-width,initial-scale=1.0">
<title>人机验证</title>
<link rel="stylesheet" href="/captcha.css">
<script src="/captcha.js" defer></script>
</head>
<body>
<div class="captcha-loading" id="captcha-loading" role="status" aria-live="polite">
<div class="captcha-spinner" aria-hidden="true"></div>
<p class="captcha-loading-text">正在加载人机验证</p>
</div>
</body>
</html>"#
    )
}

fn captcha_js() -> &'static str {
    static JS: OnceLock<String> = OnceLock::new();
    JS.get_or_init(|| {
        format!(
            r#"(function () {{
  var finished = false;
  var dark = document.documentElement.dataset.theme === "dark";
  var loading = document.getElementById("captcha-loading");
  function finish(url) {{
    if (finished) return;
    finished = true;
    window.location.replace(url);
  }}
  function fail() {{
    finish("https://{CALLBACK_HOST}/?ret=1");
  }}
  function cancel() {{
    finish("https://{CALLBACK_HOST}/?ret=2");
  }}
  function hideLoading() {{
    if (loading) loading.classList.add("hidden");
  }}
  function callback(res) {{
    if (!res) {{
      fail();
      return;
    }}
    if (res.ret === 0) {{
      var t = encodeURIComponent(res.ticket || "");
      var r = encodeURIComponent(res.randstr || "");
      finish("https://{CALLBACK_HOST}/?ret=0&ticket=" + t + "&randStr=" + r);
      return;
    }}
    if (res.ret === 2) {{
      cancel();
      return;
    }}
    fail();
  }}
  window.addEventListener("keydown", function (e) {{
    if (e.key === "Escape") {{
      e.preventDefault();
      cancel();
    }}
  }});
  function watchIframe() {{
    if (!document.body || typeof MutationObserver !== "function") return;
    var obs = new MutationObserver(function () {{
      var frame = document.querySelector("iframe");
      if (!frame) return;
      obs.disconnect();
      frame.addEventListener("load", hideLoading, {{ once: true }});
      frame.addEventListener("error", fail, {{ once: true }});
    }});
    obs.observe(document.body, {{ childList: true, subtree: true }});
  }}
  function start() {{
    if (typeof TencentCaptcha !== "function") {{
      fail();
      return;
    }}
    watchIframe();
    try {{
      var captcha = new TencentCaptcha("{APP_ID}", callback, {{
        type: "embed",
        enableDarkMode: dark ? "force" : false,
        needFeedBack: false
      }});
      captcha.show();
    }} catch (_) {{
      fail();
    }}
  }}
  var sdk = document.createElement("script");
  sdk.src = "https://turing.captcha.qcloud.com/TJCaptcha.js";
  sdk.async = true;
  sdk.addEventListener("load", start, {{ once: true }});
  sdk.addEventListener("error", fail, {{ once: true }});
  document.head.appendChild(sdk);
}})();
"#
        )
    })
}

#[must_use]
pub(crate) fn navigation_allowed(url: &Url) -> bool {
    if url.as_str() == "about:blank" {
        return true;
    }
    if url.scheme() == PROTOCOL {
        return true;
    }
    if matches!(url.scheme(), "http" | "https") && url.host_str() == Some("oopz-captcha.localhost")
    {
        return true;
    }
    url.scheme() == "https"
        && url
            .host_str()
            .is_some_and(|h| ALLOWED_TENCENT_HOSTS.contains(&h))
}

pub(crate) fn parse_callback_url(url: &Url) -> Option<AppResult<CaptchaTicket>> {
    if url.scheme() != "https" || url.host_str() != Some(CALLBACK_HOST) {
        return None;
    }
    let mut ret = None;
    let mut ticket = String::new();
    let mut rand_str = String::new();
    for (k, v) in url.query_pairs() {
        match k.as_ref() {
            "ret" => ret = Some(v.into_owned()),
            "ticket" => ticket = v.into_owned(),
            "randStr" => rand_str = v.into_owned(),
            _ => {}
        }
    }
    Some(match ret.as_deref() {
        Some("0") => {
            if ticket.is_empty() || rand_str.is_empty() || ticket.starts_with("terror_1001_") {
                Err(AppError::Other("人机验证结果无效".into()))
            } else {
                Ok(CaptchaTicket { ticket, rand_str })
            }
        }
        Some("2") => Err(AppError::Cancelled),
        _ => Err(AppError::Other("人机验证失败".into())),
    })
}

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

async fn wait_window_closed<F, G>(
    closed: &Notify,
    wait: Duration,
    is_open: F,
    destroy: G,
) -> AppResult<()>
where
    F: Fn() -> bool,
    G: FnOnce() -> AppResult<()>,
{
    let notified = closed.notified();
    tokio::pin!(notified);
    notified.as_mut().enable();
    destroy()?;
    if is_open() && tokio::time::timeout(wait, notified).await.is_err() && is_open() {
        return Err(AppError::Other("关闭旧人机验证窗口超时".into()));
    }
    Ok(())
}

async fn ensure_closed(app: &AppHandle, state: &OopzCaptchaState) -> AppResult<()> {
    let Some(existing) = app.get_webview_window(WINDOW_LABEL) else {
        return Ok(());
    };
    wait_window_closed(
        &state.closed,
        CLOSE_WAIT,
        || app.get_webview_window(WINDOW_LABEL).is_some(),
        || {
            existing
                .destroy()
                .map_err(|e| AppError::Other(e.to_string()))
        },
    )
    .await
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_callback_url_handles_success_cancel_failure_and_rejects_disaster_ticket() {
        let ok = Url::parse("https://void.oopz.vip/?ret=0&ticket=t_ok&randStr=%40abc").unwrap();
        assert_eq!(
            parse_callback_url(&ok).unwrap().unwrap(),
            CaptchaTicket {
                ticket: "t_ok".into(),
                rand_str: "@abc".into(),
            }
        );

        let disaster =
            Url::parse("https://void.oopz.vip/?ret=0&ticket=terror_1001_193162446_1&randStr=@x")
                .unwrap();
        assert!(matches!(
            parse_callback_url(&disaster).unwrap(),
            Err(AppError::Other(_))
        ));

        let missing_ticket = Url::parse("https://void.oopz.vip/?ret=0&randStr=@x").unwrap();
        assert!(matches!(
            parse_callback_url(&missing_ticket).unwrap(),
            Err(AppError::Other(_))
        ));

        let missing_rand = Url::parse("https://void.oopz.vip/?ret=0&ticket=t_ok").unwrap();
        assert!(matches!(
            parse_callback_url(&missing_rand).unwrap(),
            Err(AppError::Other(_))
        ));

        let cancelled = Url::parse("https://void.oopz.vip/?ret=2").unwrap();
        assert!(matches!(
            parse_callback_url(&cancelled).unwrap(),
            Err(AppError::Cancelled)
        ));

        let failed = Url::parse("https://void.oopz.vip/?ret=1").unwrap();
        assert!(matches!(
            parse_callback_url(&failed).unwrap(),
            Err(AppError::Other(_))
        ));

        let invalid_ret = Url::parse("https://void.oopz.vip/?ret=unknown").unwrap();
        assert!(matches!(
            parse_callback_url(&invalid_ret).unwrap(),
            Err(AppError::Other(_))
        ));

        let non_callback = Url::parse("https://example.com/?ret=0&ticket=a&randStr=b").unwrap();
        assert!(parse_callback_url(&non_callback).is_none());

        let http_callback = Url::parse("http://void.oopz.vip/?ret=0&ticket=a&randStr=b").unwrap();
        assert!(parse_callback_url(&http_callback).is_none());
    }

    #[test]
    fn navigation_allowed_enforces_strict_allowlist() {
        for allowed in [
            "oopz-captcha://localhost/",
            "oopz-captcha://localhost/?theme=dark",
            "http://oopz-captcha.localhost/",
            "https://oopz-captcha.localhost/?theme=light",
            "https://turing.captcha.qcloud.com/TJCaptcha.js",
            "https://turing.captcha.gtimg.com/1/index.html",
            "https://captcha.gtimg.com/foo",
            "https://ssl.captcha.qq.com/bar",
            "about:blank",
        ] {
            let url = Url::parse(allowed).unwrap();
            assert!(navigation_allowed(&url), "should allow {allowed}");
        }

        for denied in [
            "https://void.oopz.vip/?ret=0",
            "http://turing.captcha.qcloud.com/TJCaptcha.js",
            "https://evil.example/",
            "https://turing.captcha.qcloud.com.evil.example/",
            "javascript:alert(1)",
            "data:text/html,hi",
            "file:///etc/passwd",
        ] {
            let url = Url::parse(denied).unwrap();
            assert!(!navigation_allowed(&url), "should deny {denied}");
        }
    }

    #[test]
    fn protocol_routes_serve_strict_csp_and_static_assets() {
        let html_dark = serve_request("/", true);
        assert_eq!(html_dark.status(), 200);
        let csp = html_dark
            .headers()
            .get("Content-Security-Policy")
            .unwrap()
            .to_str()
            .unwrap();
        assert!(!csp.contains("'unsafe-eval'"));
        assert!(csp.contains("script-src 'self' https://turing.captcha.qcloud.com"));
        assert!(csp.contains("https://turing.captcha.gtimg.com"));
        assert!(csp.contains("https://captcha.gtimg.com"));
        assert!(csp.contains("https://ssl.captcha.qq.com"));
        assert!(csp.contains("frame-src https://turing.captcha.qcloud.com"));
        assert!(csp.contains("child-src https://turing.captcha.qcloud.com"));
        assert!(csp.contains("connect-src 'self' https://turing.captcha.qcloud.com"));
        let script_src = csp
            .split(';')
            .find(|s| s.trim_start().starts_with("script-src"))
            .unwrap();
        assert!(!script_src.contains("'unsafe-inline'"));

        let body = String::from_utf8(html_dark.body().clone()).unwrap();
        assert!(body.contains(r#"data-theme="dark""#));
        assert!(body.contains(r#"href="/captcha.css""#));
        assert!(body.contains(r#"src="/captcha.js""#));
        assert!(body.contains("正在加载人机验证"));
        assert!(!body.contains("<script>"));
        assert!(!body.contains("onerror="));
        assert!(!body.contains("style="));

        let html_light = serve_request("", false);
        let body_light = String::from_utf8(html_light.body().clone()).unwrap();
        assert!(body_light.contains(r#"data-theme="light""#));

        let js_resp = serve_request("/captcha.js", true);
        assert_eq!(js_resp.status(), 200);
        assert_eq!(
            js_resp.headers().get("Content-Type").unwrap(),
            "application/javascript; charset=utf-8"
        );
        let js = String::from_utf8(js_resp.body().clone()).unwrap();
        assert!(js.contains(r#"enableDarkMode: dark ? "force" : false"#));
        assert!(js.contains(r#"e.key === "Escape""#));
        assert!(js.contains("https://void.oopz.vip/?ret=2"));
        assert!(js.contains("https://turing.captcha.qcloud.com/TJCaptcha.js"));

        let css_resp = serve_request("/captcha.css", false);
        assert_eq!(css_resp.status(), 200);
        assert_eq!(
            css_resp.headers().get("Content-Type").unwrap(),
            "text/css; charset=utf-8"
        );
        let css = String::from_utf8(css_resp.body().clone()).unwrap();
        assert!(css.contains(r#":root[data-theme="dark"]"#));
        assert!(css.contains(".captcha-loading"));

        assert_eq!(serve_request("/missing", false).status(), 404);
    }

    #[test]
    fn generation_guard_only_matches_current_generation() {
        let state = OopzCaptchaState::default();
        let (tx1, _rx1) = oneshot::channel();
        let g1 = state.start(tx1).unwrap();
        assert!(state.is_current(g1));

        let (tx2, _rx2) = oneshot::channel();
        let g2 = state.start(tx2).unwrap();
        assert!(!state.is_current(g1));
        assert!(state.is_current(g2));

        state.resolve(g1, Err(AppError::Other("stale".into())));
        assert!(state.is_current(g2));
    }

    #[tokio::test]
    async fn wait_window_closed_handles_enabled_notify_and_timeout() {
        let closed = Notify::new();
        wait_window_closed(
            &closed,
            Duration::from_millis(200),
            || true,
            || {
                closed.notify_waiters();
                Ok(())
            },
        )
        .await
        .unwrap();

        let err = wait_window_closed(&closed, Duration::from_millis(10), || true, || Ok(()))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("超时"));
    }

    #[test]
    fn center_over_main_skips_minimized_invisible_and_offscreen_windows() {
        let monitors = [(0, 0, 1920, 1080)];
        assert_eq!(
            center_over_main(true, true, 1.0, (100, 100), (1200, 800), &monitors),
            None
        );
        assert_eq!(
            center_over_main(false, false, 1.0, (100, 100), (1200, 800), &monitors),
            None
        );
        assert_eq!(
            center_over_main(true, false, 1.0, (-32000, -32000), (1200, 800), &monitors),
            None
        );
        assert_eq!(
            center_over_main(true, false, 1.0, (100, 100), (0, 800), &monitors),
            None
        );
        assert_eq!(
            center_over_main(true, false, 1.0, (100, 100), (1200, 800), &monitors),
            Some((490.0, 290.0))
        );
    }
}
