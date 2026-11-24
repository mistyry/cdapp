use std::sync::OnceLock;

use tauri::{AppHandle, Manager};
use url::Url;

use super::state::CaptchaTicket;
use crate::error::{AppError, AppResult};

pub(super) const PROTOCOL: &str = "oopz-captcha";
const APP_ID: &str = "193162446";
const CALLBACK_HOST: &str = "void.oopz.vip";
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

pub(crate) fn protocol(builder: tauri::Builder<tauri::Wry>) -> tauri::Builder<tauri::Wry> {
    builder.register_uri_scheme_protocol(PROTOCOL, |ctx, request| {
        let uri = request.uri();
        let dark = is_dark_theme(ctx.app_handle(), uri.query());
        serve_request(uri.path(), dark)
    })
}

pub(super) fn serve_request(path: &str, dark: bool) -> tauri::http::Response<Vec<u8>> {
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

pub(super) fn is_dark_theme(app: &AppHandle, query: Option<&str>) -> bool {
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
