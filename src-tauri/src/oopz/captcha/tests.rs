use std::time::Duration;

use tokio::sync::{Notify, oneshot};
use url::Url;

use super::protocol::serve_request;
use super::state::wait_window_closed;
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
