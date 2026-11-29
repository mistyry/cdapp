use super::auth::parse_login_response;
use super::*;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[test]
fn host_allowlist_accepts_only_known_oopz_gateways() {
    assert_eq!(allowed_host("gateway.oopz.cn"), Some("gateway.oopz.cn"));
    assert_eq!(allowed_host("gateway-n.oopz.cn"), Some("gateway-n.oopz.cn"));
    assert_eq!(allowed_host("evil.example"), None);
    assert!(OopzApi::new_anon(Some("evil.example"), "dev-1".into()).is_err());
    assert!(OopzApi::new_anon(Some("gateway-n.oopz.cn"), "dev-1".into()).is_ok());
}

#[test]
fn error_mapping_handles_unauthorized_and_rate_limit() {
    let u1 = unwrap_response(&serde_json::json!({
        "status": false,
        "code": "401",
        "message": "登录已过期"
    }))
    .unwrap_err();
    assert!(matches!(u1, AppError::Unauthorized(ref m) if m == "登录已过期"));

    let u2 = unwrap_response(&serde_json::json!({
        "status": false,
        "code": "UNAUTHORIZED",
        "error": "invalid"
    }))
    .unwrap_err();
    assert!(matches!(u2, AppError::Unauthorized(_)));

    let r = unwrap_response(&serde_json::json!({
        "status": false,
        "code": "400",
        "data": { "type": "ERROR_RETRY_LIMIT" },
        "message": "too many"
    }))
    .unwrap_err();
    assert!(matches!(r, AppError::RateLimited));

    let biz = unwrap_response(&serde_json::json!({
        "status": false,
        "code": "1002",
        "message": "验证码错误"
    }))
    .unwrap_err();
    assert!(matches!(biz, AppError::Api { code: 1002, ref message } if message == "验证码错误"));

    let disabled = parse_login_response(&serde_json::json!({
        "status": "DISABLED"
    }))
    .err()
    .unwrap();
    assert!(matches!(disabled, AppError::Unauthorized(ref m) if m == "账号已被禁用"));
}

#[tokio::test]
async fn signed_headers_and_http_status_mapping_work() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        for resp_line in [
            (
                "HTTP/1.1 200 OK",
                r#"{"status":true,"code":"200","data":{"checkResult":1}}"#,
            ),
            (
                "HTTP/1.1 200 OK",
                r#"{"status":true,"code":"200","data":{"checkResult":0}}"#,
            ),
            ("HTTP/1.1 401 Unauthorized", "{}"),
            (
                "HTTP/1.1 429 Too Many Requests",
                r#"{"status":false,"code":"429","message":"busy"}"#,
            ),
            (
                "HTTP/1.1 500 Internal Server Error",
                r#"{"status":false,"code":"500","message":"server error"}"#,
            ),
        ] {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap();
            let raw = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
            assert!(raw.contains("oopz-request-id:"), "{raw}");
            assert!(raw.contains("oopz-time:"), "{raw}");
            assert!(raw.contains("oopz-app-version-number: 91507"), "{raw}");
            assert!(raw.contains("oopz-device-id: dev-abc"), "{raw}");
            assert!(raw.contains("oopz-web: true"), "{raw}");
            assert!(raw.contains("oopz-platform: windows"), "{raw}");
            assert!(raw.contains("oopz-channel: web"), "{raw}");
            assert!(raw.contains("oopz-person: uid-1"), "{raw}");
            assert!(raw.contains("oopz-signature: sig-1"), "{raw}");
            assert!(raw.contains("oopz-sign:"), "{raw}");
            let body = resp_line.1;
            let resp = format!(
                "{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_line.0,
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        "dev-abc".into(),
        Some(("uid-1".into(), "sig-1".into())),
    )
    .unwrap();
    api.login_check().await.unwrap();
    assert!(matches!(
        api.login_check().await,
        Err(AppError::Unauthorized(ref m)) if m == "会话已过期"
    ));
    assert!(matches!(
        api.login_check().await,
        Err(AppError::Unauthorized(ref m)) if m == "凭据无效"
    ));
    assert!(matches!(
        api.login_check().await,
        Err(AppError::RateLimited)
    ));
    assert!(matches!(
        api.login_check().await,
        Err(AppError::Api { code: 500, ref message }) if message == "server error"
    ));
}

#[test]
fn parses_scc_and_oopz_business_codes() {
    let scc = unwrap_response(&serde_json::json!({
        "status": true,
        "code": "SCC.000.00001",
        "data": {"ok": true}
    }))
    .unwrap();
    assert_eq!(scc["ok"], true);

    let saved = unwrap_response(&serde_json::json!({
        "status": true,
        "code": "ERR.000.00018",
        "message": "保存成功",
        "data": null
    }))
    .unwrap();
    assert!(saved.is_null());

    assert!(
        unwrap_response(&serde_json::json!({
            "status": false,
            "code": "ERR.000.00018",
            "message": "失败"
        }))
        .is_err()
    );

    let pw = unwrap_response(&serde_json::json!({
        "status": false,
        "code": "ERR.003.00011",
        "message": ""
    }))
    .unwrap_err();
    assert!(matches!(pw, AppError::Api { code: 40310, .. }));

    let tier = unwrap_response(&serde_json::json!({
        "status": false,
        "code": "ERR.010.00003",
        "message": ""
    }))
    .unwrap_err();
    assert!(matches!(tier, AppError::Api { code: 40303, .. }));

    let no_enter = unwrap_response(&serde_json::json!({
        "status": false,
        "code": "ERR.003.00001",
        "message": "仅受邀成员可进入"
    }))
    .unwrap_err();
    assert!(matches!(
        no_enter,
        AppError::Api { code: 403, ref message } if message == "仅受邀成员可进入"
    ));

    let no_enter_fallback = unwrap_response(&serde_json::json!({
        "status": false,
        "code": "ERR.003.00001",
        "message": ""
    }))
    .unwrap_err();
    assert!(matches!(
        no_enter_fallback,
        AppError::Api { code: 403, ref message } if message == "没有权限进入该频道"
    ));
}

#[test]
fn detects_image_dimensions_and_rejects_plain_text() {
    let mut png = Vec::from(&b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR"[..]);
    png.extend_from_slice(&1280u32.to_be_bytes());
    png.extend_from_slice(&720u32.to_be_bytes());
    png.extend_from_slice(&[8, 6, 0, 0, 0]);
    assert_eq!(image_dimensions(&png), Some((1280, 720)));

    let gif = b"GIF89a\x20\x03\x58\x02";
    assert_eq!(image_dimensions(gif), Some((800, 600)));

    assert_eq!(image_dimensions(b"hello world plain text"), None);
}

#[test]
fn parses_agora_007_token_app_id_and_channel() {
    let token = "007eJwAhQB6/yAA8BjBcQi64IYb8KQ0tOH2m0N5L8VMJgXqYEmI8AJ5ZYIgADM1OGVlYmNlYWRiOTRjMmE5ZmQ5MWVjZDdiMzQxNjAywK76aoDeKABZtbUFAQABAAEAAQCAUQEAHAAwMUo1RlczS0pRS0dTU1BCNjQySlBFUEVZWV9hCQA4NzEzNTUyMTEDANvVKo4=";
    let parsed = parse_rtc_binding(token).unwrap();
    assert_eq!(parsed.app_id, "358eebceadb94c2a9fd91ecd7b341602");
    assert_eq!(parsed.channel, "01J5FW3KJQKGSSPB642JPEPEYY_a");
    assert_eq!(parsed.uid, "871355211");
}

async fn read_test_http_request(sock: &mut tokio::net::TcpStream) -> (String, Value) {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    let header_end = loop {
        let n = sock.read(&mut tmp).await.unwrap();
        if n == 0 {
            break buf.len();
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let path = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("")
        .to_owned();
    let content_len = head
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case("content-length")
                .then(|| v.trim().parse::<usize>().ok())
                .flatten()
        })
        .unwrap_or(0);
    while buf.len() < header_end + content_len {
        let n = sock.read(&mut tmp).await.unwrap();
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body_json: Value =
        serde_json::from_slice(&buf[header_end..header_end + content_len]).unwrap();
    (path, body_json)
}

#[tokio::test]
async fn edit_recall_and_reaction_use_flat_payloads_and_voice_channel_type() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, Value)>::new()));
    let sink = captured.clone();
    let server = tokio::spawn(async move {
        for _ in 0..7 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (path, body_json) = read_test_http_request(&mut sock).await;
            sink.lock().unwrap().push((path, body_json));
            let ok_body = r#"{"status":true,"code":"200","data":{}}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                ok_body.len(),
                ok_body
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        "dev-abc".into(),
        Some(("uid-1".into(), "sig-1".into())),
    )
    .unwrap();
    api.edit_gim_message("a1", "c1", "m1", "100", "next", false)
        .await
        .unwrap();
    api.edit_gim_message("a1", "v1", "m2", "101", "next-v", true)
        .await
        .unwrap();
    api.edit_im_message("s1", "u2", "m3", "102", "next-dm")
        .await
        .unwrap();
    api.recall_gim("a1", "c1", "m1", "100", false)
        .await
        .unwrap();
    api.recall_gim("a1", "v1", "m2", "101", true).await.unwrap();
    api.gim_reaction("a1", "c1", "m1", "👍", "u1", true, false)
        .await
        .unwrap();
    api.gim_reaction("a1", "v1", "m2", "👍", "u1", true, true)
        .await
        .unwrap();
    server.await.unwrap();

    let items = captured.lock().unwrap();
    assert_eq!(items.len(), 7);

    let (p0, b0) = &items[0];
    assert_eq!(p0, "/im/session/v1/editGimMessage?a=a1&c=c1");
    assert!(b0.get("message").is_none());
    assert!(b0.get("channelType").is_none());
    assert_eq!(b0["text"], "next");
    assert_eq!(b0["messageId"], "m1");
    assert!(
        b0["clientMessageId"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
    );
    assert_eq!(b0["attachments"], json!([]));

    let (p1, b1) = &items[1];
    assert_eq!(p1, "/im/session/v1/editGimMessage?a=a1&c=v1");
    assert!(b1.get("message").is_none());
    assert_eq!(b1["channelType"], "VOICE");
    assert_eq!(b1["text"], "next-v");
    assert!(
        b1["clientMessageId"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
    );
    assert_eq!(b1["attachments"], json!([]));

    let (p2, b2) = &items[2];
    assert_eq!(p2, "/im/session/v1/editImMessage?c=s1");
    assert!(b2.get("message").is_none());
    assert!(b2.get("channelType").is_none());
    assert_eq!(b2["target"], "u2");
    assert_eq!(b2["text"], "next-dm");
    assert!(
        b2["clientMessageId"]
            .as_str()
            .is_some_and(|s| !s.is_empty())
    );
    assert_eq!(b2["attachments"], json!([]));

    let (p3, b3) = &items[3];
    assert!(!p3.contains("channelType=VOICE"));
    assert!(b3.get("channelType").is_none());

    let (p4, b4) = &items[4];
    assert!(p4.starts_with("/im/session/v1/recallGim?"));
    assert!(p4.contains("channelType=VOICE"));
    assert_eq!(b4["channelType"], "VOICE");

    let (p5, b5) = &items[5];
    assert_eq!(p5, "/im/session/v1/gimReaction?a=a1&c=c1");
    assert!(b5.get("channelType").is_none());

    let (p6, b6) = &items[6];
    assert_eq!(p6, "/im/session/v1/gimReaction?a=a1&c=v1");
    assert_eq!(b6["channelType"], "VOICE");
}
