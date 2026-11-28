use super::dm::dm_delete_result;
use super::user::valid_user_id;
use super::voice::golive_active;
use super::*;

#[test]
fn golive_owned_by_expire() {
    let info = |std: u64, pro: u64| json!({ "items": [{ "id": 10015, "expire": std }, { "id": 10016, "expire": pro }] });
    assert!(!golive_active(&info(0, 0), 100));
    assert!(golive_active(&info(200, 0), 100));
    assert!(golive_active(&info(0, 200), 100));
    assert!(!golive_active(&info(50, 0), 100));
    assert!(!golive_active(
        &json!({ "items": [{ "id": 1, "expire": 200 }] }),
        100
    ));
    assert!(!golive_active(&json!({}), 100));
}

#[test]
fn upload_size_checked_locally() {
    assert!(check_upload(0).is_err());
    assert!(check_upload(1).is_ok());
    assert!(check_upload(UPLOAD_LIMIT).is_ok());
    let e = check_upload(UPLOAD_LIMIT + 1).unwrap_err();
    assert_eq!(e.kind(), crate::error::ErrorKind::Local);
}

#[test]
fn client_error_body_keeps_code() {
    let e = client_error(
        br#"{"code":40310,"message":"\u9891\u9053\u5bc6\u7801\u9519\u8bef","data":[]}"#,
    )
    .unwrap();
    assert!(matches!(e, AppError::Api { code: 40310, .. }));
    let nested = client_error(
        br#"{"code":40000,"message":{"name":["\u7a0b\u5e8f/\u6e38\u620f\u540d\u79f0\u53ea\u80fd\u5305\u542b\u81f3\u591a60\u4e2a\u5b57\u7b26\u3002"]}}"#,
    )
    .unwrap();
    assert!(
        matches!(nested, AppError::Api { code: 40000, ref message } if message == "程序/游戏名称只能包含至多60个字符。")
    );
    let arr_msg =
        client_error(r#"{"code":40000,"message":["首条错误","次条错误"]}"#.as_bytes()).unwrap();
    assert!(matches!(arr_msg, AppError::Api { code: 40000, ref message } if message == "首条错误"));
    assert!(matches!(
        client_error(br#"{"code":401,"message":"x"}"#),
        Some(AppError::Unauthorized(_))
    ));
    assert!(client_error(b"<html>").is_none());
    assert!(client_error(br#"{"code":0}"#).is_none());
}

#[tokio::test]
async fn http_401_status_is_unauthorized() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        for body in [r#"{"code":0,"message":"token 失效"}"#, "<html>"] {
            let (mut s, _) = l.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf).await;
            let resp = format!(
                "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            s.write_all(resp.as_bytes()).await.unwrap();
        }
    });
    let api = Api::new(None).unwrap();
    for _ in 0..2 {
        let resp = api
            .http
            .get(format!("http://{addr}/api/v3/gateway/index"))
            .send()
            .await
            .unwrap();
        let e = Api::finish(resp).await.unwrap_err();
        assert!(matches!(e, AppError::Unauthorized(_)), "{e:?}");
    }
}

#[test]
fn code_401_is_unauthorized() {
    let e = unwrap(json!({"code": 401, "message": "请重新登录", "data": {}})).unwrap_err();
    assert!(matches!(e, AppError::Unauthorized(ref m) if m == "请重新登录"));
    assert!(matches!(
        unwrap(json!({"code": 40000, "message": "x", "data": {}})),
        Err(AppError::Api { code: 40000, .. })
    ));
    assert_eq!(unwrap(json!({"code": 0, "data": 1})).unwrap(), json!(1));
}

#[test]
fn dm_repeat_delete_is_settled() {
    assert!(dm_delete_result(&json!({"code": 40001, "message": "", "data": {}})).is_ok());
    let e = dm_delete_result(&json!({"code": 40000, "message": "", "data": {}})).unwrap_err();
    assert!(matches!(e, AppError::Api { code: 40000, ref message } if message == "请求被拒绝"));
    assert_eq!(e.kind(), crate::error::ErrorKind::Rejected);
    assert!(matches!(
        dm_delete_result(&Value::Null),
        Err(AppError::Api { code: 400, .. })
    ));
}

#[test]
fn reaction_already_settled_is_success() {
    let api = |m: &str| AppError::Api {
        code: 40000,
        message: m.into(),
    };
    assert!(reaction_settled(true, &api("你已经点过该表情")));
    assert!(reaction_settled(false, &api("该reaction不存在")));
    assert!(!reaction_settled(false, &api("你已经点过该表情")));
    assert!(!reaction_settled(true, &api("该reaction不存在")));
    assert!(!reaction_settled(true, &api("表情无效")));
    assert!(!reaction_settled(
        true,
        &AppError::Api {
            code: 40012,
            message: "你已经点过该表情".into()
        }
    ));
}

#[test]
fn personal_emoji_detection() {
    assert!(super::is_personal_emoji("1/22/abc"));
    assert!(!super::is_personal_emoji("100/abc"));
    assert!(!super::is_personal_emoji("👍"));
}

pub(super) async fn read_http_request(
    sock: &mut tokio::net::TcpStream,
) -> (String, String, Vec<(String, String)>, Vec<u8>) {
    use tokio::io::AsyncReadExt;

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
    let mut lines = head.lines();
    let req_line = lines.next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let path = parts.next().unwrap_or("").to_owned();
    let mut headers = Vec::new();
    let mut content_len = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_owned();
            if key == "content-length" {
                content_len = val.parse().unwrap_or(0);
            }
            headers.push((key, val));
        }
    }
    while buf.len() < header_end + content_len {
        let n = sock.read(&mut tmp).await.unwrap();
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
    }
    let body = buf[header_end..header_end + content_len].to_vec();
    (method, path, headers, body)
}

#[tokio::test]
async fn activity_endpoints_send_expected_methods_headers_and_bodies() {
    use tokio::io::AsyncWriteExt;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = captured.clone();
    let server = tokio::spawn(async move {
        let responses = [
            r#"{"code":0,"message":"ok","data":[{"id":3,"name":"英雄联盟"}]}"#,
            r#"{"code":0,"message":"ok","data":{}}"#,
            r#"{"code":0,"message":"ok","data":{}}"#,
            r#"{"code":0,"message":"ok","data":{}}"#,
            r#"{"code":0,"message":"ok","data":{}}"#,
        ];
        for body in responses {
            let (mut sock, _) = listener.accept().await.unwrap();
            let req = read_http_request(&mut sock).await;
            sink.lock().unwrap().push(req);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let api = Api::with_base_url_for_test(format!("http://{addr}"), Some("tok-1".into())).unwrap();
    let games = api.games().await.unwrap();
    assert_eq!(games[0]["id"], 3);
    api.set_game_activity(3, "sess-123").await.unwrap();
    api.set_game_activity(0, "sess-123").await.unwrap();
    api.set_music_activity("cloudmusic", "周杰伦", "晴天", "sess-123")
        .await
        .unwrap();
    api.clear_music_activity("sess-123").await.unwrap();
    server.await.unwrap();

    let reqs = captured.lock().unwrap();
    assert_eq!(reqs.len(), 5);
    let header_of = |idx: usize, key: &str| -> Option<String> {
        reqs[idx]
            .2
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };

    assert_eq!(reqs[0].0, "GET");
    assert_eq!(reqs[0].1, "/api/v2/games");
    assert_eq!(header_of(0, "authorization").as_deref(), Some("tok-1"));

    assert_eq!(reqs[1].0, "PATCH");
    assert_eq!(reqs[1].1, "/api/v2/games/activity/3");
    assert_eq!(
        header_of(1, "x-client-sessionid").as_deref(),
        Some("sess-123")
    );

    assert_eq!(reqs[2].0, "PATCH");
    assert_eq!(reqs[2].1, "/api/v2/games/activity/0");
    assert_eq!(
        header_of(2, "x-client-sessionid").as_deref(),
        Some("sess-123")
    );

    assert_eq!(reqs[3].0, "POST");
    assert_eq!(reqs[3].1, "/api/v2/games/music-activity");
    assert_eq!(
        header_of(3, "x-client-sessionid").as_deref(),
        Some("sess-123")
    );
    let music_body: Value = serde_json::from_slice(&reqs[3].3).unwrap();
    assert_eq!(
        music_body,
        json!({
            "software": "cloudmusic",
            "singer": "周杰伦",
            "music_name": "晴天",
        })
    );

    assert_eq!(reqs[4].0, "POST");
    assert_eq!(reqs[4].1, "/api/v2/games/music-activity");
    assert_eq!(
        header_of(4, "x-client-sessionid").as_deref(),
        Some("sess-123")
    );
    let clear_body: Value = serde_json::from_slice(&reqs[4].3).unwrap();
    assert_eq!(clear_body, json!({}));
}

#[tokio::test]
async fn members_endpoint_sends_v2_path_query_and_optional_session_header() {
    use tokio::io::AsyncWriteExt;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = captured.clone();
    let server = tokio::spawn(async move {
        let body = r#"{"code":0,"message":"ok","data":{"data":[{"id":"u1","username":"u1","nickname":"甲","identify_num":"0001","avatar":"","online":true,"bot":false,"roles":[],"color":0,"game":{"id":3,"name":"英雄联盟","game_type":0}}],"user_count":60,"online_count":10,"offline_count":50}}"#;
        for _ in 0..2 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let req = read_http_request(&mut sock).await;
            sink.lock().unwrap().push(req);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let api = Api::with_base_url_for_test(format!("http://{addr}"), Some("tok-m".into())).unwrap();
    let p2 = api
        .members("g-42", Some("ch-9"), 2, Some("sess-99"))
        .await
        .unwrap();
    assert_eq!(p2.page, 2);
    assert_eq!(p2.page_total, 2);
    assert_eq!(p2.items.len(), 1);
    assert_eq!(
        p2.items[0].activity.as_ref().map(|a| a.name.as_str()),
        Some("英雄联盟")
    );

    let p1 = api.members("g-42", None, 0, None).await.unwrap();
    assert_eq!(p1.page, 1);
    server.await.unwrap();

    let reqs = captured.lock().unwrap();
    assert_eq!(reqs.len(), 2);
    let header_of = |idx: usize, key: &str| -> Option<String> {
        reqs[idx]
            .2
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.clone())
    };

    assert_eq!(reqs[0].0, "GET");
    assert_eq!(
        reqs[0].1,
        "/api/v2/guilds/users-v2/g-42?offset=50&perPage=50&c=ch-9"
    );
    assert_eq!(header_of(0, "authorization").as_deref(), Some("tok-m"));
    assert_eq!(
        header_of(0, "x-client-sessionid").as_deref(),
        Some("sess-99")
    );

    assert_eq!(reqs[1].0, "GET");
    assert_eq!(
        reqs[1].1,
        "/api/v2/guilds/users-v2/g-42?offset=0&perPage=50"
    );
    assert_eq!(header_of(1, "authorization").as_deref(), Some("tok-m"));
    assert_eq!(header_of(1, "x-client-sessionid"), None);
}

#[tokio::test]
async fn custom_game_endpoints_send_expected_methods_and_payloads() {
    use tokio::io::AsyncWriteExt;

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = captured.clone();
    let server = tokio::spawn(async move {
        let replies = [
            (
                "200 OK",
                r#"{"id":3287666,"name":"测试程序","type":1,"process_name":["demo"],"activity_shown":true,"hidden":false,"created_at":1700000000}"#,
            ),
            ("200 OK", r#"{"code":0,"message":"操作成功","data":{}}"#),
            ("204 No Content", ""),
        ];
        for (status, body) in replies {
            let (mut sock, _) = listener.accept().await.unwrap();
            let req = read_http_request(&mut sock).await;
            sink.lock().unwrap().push(req);
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let api = Api::with_base_url_for_test(format!("http://{addr}"), Some("tok-c".into())).unwrap();
    let created = api
        .upsert_custom_game("测试程序", "demo", 1_700_000_000)
        .await
        .unwrap();
    assert_eq!(created["id"], 3_287_666);
    api.set_custom_game_hidden(3_287_666, true).await.unwrap();
    api.delete_custom_game(3_287_666).await.unwrap();
    server.await.unwrap();

    let reqs = captured.lock().unwrap();
    assert_eq!(reqs.len(), 3);
    assert_eq!(reqs[0].0, "POST");
    assert_eq!(reqs[0].1, "/api/v2/games");
    let upsert_body: Value = serde_json::from_slice(&reqs[0].3).unwrap();
    assert_eq!(
        upsert_body,
        json!({
            "name": "测试程序",
            "process_name": "demo",
            "start_time": 1_700_000_000,
        })
    );
    assert!(upsert_body["process_name"].is_string());

    assert_eq!(reqs[1].0, "POST");
    assert_eq!(reqs[1].1, "/api/v3/game/set-custom-info-hidden");
    let hide_body: Value = serde_json::from_slice(&reqs[1].3).unwrap();
    assert_eq!(hide_body, json!({ "game_id": "3287666", "hidden": true }));

    assert_eq!(reqs[2].0, "DELETE");
    assert_eq!(reqs[2].1, "/api/v2/games/3287666");
}

#[test]
fn valid_user_id_rejects_path_traversal_and_percent() {
    assert_eq!(valid_user_id(" 12345 ").unwrap(), "12345");
    for bad in [
        "", "   ", ".", "..", " .. ", "12%2f34", "a/b", "a?b", "a#b", "a\\b", "a b",
    ] {
        assert!(valid_user_id(bad).is_err(), "expected invalid: {bad:?}");
    }
}
