use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::net::TcpListener;

use super::super::perms;
use super::tests::read_http_request;
use super::*;

fn sample_create_replies() -> [(&'static str, &'static str); 9] {
    [
        (
            "200 OK",
            r#"{"id":"ch1","guild_id":"g1","name":"帖子1","type":4,"is_category":0,"parent_id":"cat1","level":1,"topic":"简介","slow_mode":60000,"slow_mode_reply":15000,"default_layout":1,"sort_order":1,"limit_amount":0,"voice_quality":"2","has_password":false,"is_private":false,"default_display":0,"permission_sync":1,"permission_overwrites":[],"permission_users":[]}"#,
        ),
        ("204 No Content", ""),
        ("200 OK", r#"{"role_id":77,"allow":2048,"deny":0}"#),
        ("204 No Content", ""),
        ("200 OK", r#"{"user_id":"u2","allow":2048,"deny":0}"#),
        ("200 OK", r#"{"role_id":0,"allow":0,"deny":2048}"#),
        (
            "200 OK",
            r#"{"id":"ch1","guild_id":"g1","name":"帖子1","type":4,"is_category":0,"parent_id":"cat1","level":1,"topic":"简介","slow_mode":60000,"slow_mode_reply":15000,"default_layout":1,"sort_order":1,"limit_amount":0,"voice_quality":"2","has_password":false,"is_private":true,"default_display":0,"permission_sync":0,"permission_overwrites":[{"role_id":0,"allow":0,"deny":2048},{"role_id":77,"allow":2048,"deny":0}],"permission_users":[{"user_id":"u2","allow":2048,"deny":0}]}"#,
        ),
        (
            "200 OK",
            r#"{"id":"ch1","guild_id":"g1","name":"帖子1改","type":4,"is_category":0,"parent_id":"cat1","level":2,"topic":"新简介","slow_mode":60000,"slow_mode_reply":15000,"default_layout":2,"sort_order":2,"limit_amount":0,"voice_quality":"2","has_password":false,"is_private":true,"default_display":0,"permission_sync":0,"permission_overwrites":[],"permission_users":[]}"#,
        ),
        ("204 No Content", ""),
    ]
}

type RawReq = (String, String, Vec<(String, String)>, Vec<u8>);

fn assert_req_json(req: &RawReq, method: &str, path: &str, expected: &Value) {
    assert_eq!((req.0.as_str(), req.1.as_str()), (method, path));
    let body: Value = serde_json::from_slice(&req.3).unwrap();
    assert_eq!(&body, expected);
}

fn assert_private_create_requests(reqs: &[RawReq]) {
    assert_eq!(reqs.len(), 9);
    assert_eq!(
        (reqs[0].0.as_str(), reqs[0].1.as_str()),
        ("POST", "/api/v2/channels")
    );
    assert_req_json(
        &reqs[1],
        "POST",
        "/api/v2/channel-roles",
        &json!({"channel_id": "ch1", "role_id": 77}),
    );
    assert_req_json(
        &reqs[2],
        "PATCH",
        "/api/v2/channel-roles/ch1",
        &json!({"role_id": 77, "allow": perms::VIEW, "deny": 0}),
    );
    assert_req_json(
        &reqs[3],
        "POST",
        "/api/v2/channel-roles",
        &json!({"channel_id": "ch1", "user_id": "u2"}),
    );
    assert_req_json(
        &reqs[4],
        "PATCH",
        "/api/v2/channel-roles/ch1",
        &json!({"user_id": "u2", "allow": perms::VIEW, "deny": 0}),
    );
    assert_req_json(
        &reqs[5],
        "PATCH",
        "/api/v2/channel-roles/ch1",
        &json!({"role_id": 0, "allow": 0, "deny": perms::VIEW}),
    );
    assert_eq!(
        (reqs[6].0.as_str(), reqs[6].1.as_str()),
        ("GET", "/api/v2/channels/ch1")
    );
    assert_req_json(
        &reqs[7],
        "PATCH",
        "/api/v2/channels/ch1",
        &json!({"level": 2, "parent_id": "cat1"}),
    );
    assert_eq!(
        (reqs[8].0.as_str(), reqs[8].1.as_str()),
        ("DELETE", "/api/v2/channels/ch1")
    );
}

#[tokio::test]
async fn kook_channel_crud_sort_and_private_init_hit_v2_endpoints() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let sink = captured.clone();

    let server = tokio::spawn(async move {
        for (status, body) in sample_create_replies() {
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

    let api = Api::with_base_url_for_test(format!("http://{addr}"), Some("tok".into())).unwrap();
    let created = api
        .create_channel(&KookChannelCreateReq {
            guild_id: "g1".into(),
            name: "帖子1".into(),
            is_category: false,
            channel_type: Some(4),
            parent_id: Some("cat1".into()),
            topic: Some("简介".into()),
            slow_mode: Some(60_000),
            slow_mode_reply: Some(15_000),
            default_layout: Some(1),
            sort_order: Some(1),
            limit_amount: None,
            voice_quality: None,
            password: None,
            private: true,
            private_role_ids: vec![0, 77, 77],
            private_user_ids: vec!["u2".into()],
        })
        .await
        .unwrap();
    assert!(created.is_private);
    assert_eq!(
        (created.overwrites.len(), created.user_overwrites.len()),
        (2, 1)
    );

    let sorted = api
        .sort_channel("ch1", 2, Some("cat1"), Some("g1"))
        .await
        .unwrap();
    assert_eq!(
        (sorted.level, sorted.default_layout, sorted.sort_order),
        (2, 2, 2)
    );

    api.delete_channel("ch1", Some("g1")).await.unwrap();
    server.await.unwrap();
    assert_private_create_requests(&captured.lock().unwrap());
}

#[tokio::test]
async fn kook_channel_roles_sanitizes_allow_denies_everyone_delete_and_uses_v2_sync() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let sink = captured.clone();

    let server = tokio::spawn(async move {
        let replies: [(&str, &str); 5] = [
            (
                "200 OK",
                r#"{"permission_sync":0,"permission_overwrites":[{"role_id":0,"allow":2048,"deny":4096}],"permission_users":[{"user_id":"u9","allow":2048,"deny":0,"user":{"id":"u9","username":"甲","nickname":"甲昵称","identify_num":"0009","avatar":"https://a"}}]}"#,
            ),
            ("200 OK", r#"{"role_id":5,"allow":2048,"deny":4096}"#),
            ("204 No Content", ""),
            (
                "200 OK",
                r#"{"permission_overwrites":[{"role_id":0,"allow":0,"deny":4096}],"permission_users":[]}"#,
            ),
            (
                "200 OK",
                r#"{"code":0,"message":"ok","data":{"items":[{"id":"u9","username":"甲","nickname":"甲昵称","identify_num":"0009","avatar":"https://a","bot":false}]}}"#,
            ),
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

    let api = Api::with_base_url_for_test(format!("http://{addr}"), Some("tok".into())).unwrap();
    let perms_get = api.channel_roles("ch9").await.unwrap();
    assert!(!perms_get.permission_sync);
    assert_eq!(perms_get.user_overwrites[0].nickname, "甲昵称");

    let updated = api
        .update_channel_role(
            "ch9",
            Some(5),
            None,
            perms::VIEW | perms::SEND,
            perms::SEND,
            Some("g1"),
        )
        .await
        .unwrap();
    assert_eq!((updated.allow, updated.deny), (perms::VIEW, perms::SEND));

    assert!(
        api.delete_channel_role("ch9", Some(0), None, Some("g1"))
            .await
            .is_err()
    );
    api.delete_channel_role("ch9", Some(5), None, Some("g1"))
        .await
        .unwrap();

    let synced = api.sync_channel_roles("ch9", Some("g1")).await.unwrap();
    assert!(synced.permission_sync);
    assert_eq!(synced.overwrites.len(), 1);
    assert_eq!(synced.overwrites[0].deny, perms::SEND);

    let found = api.search_guild_members("g1", "甲", 1).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "u9");
    server.await.unwrap();

    let reqs = captured.lock().unwrap();
    assert_eq!(reqs.len(), 5);
    assert_eq!(reqs[0].1, "/api/v2/channel-roles?channel_id=ch9");
    let patch_body: Value = serde_json::from_slice(&reqs[1].3).unwrap();
    assert_eq!(
        patch_body,
        json!({"role_id": 5, "allow": perms::VIEW, "deny": perms::SEND})
    );
    assert_eq!(
        (reqs[2].0.as_str(), reqs[2].1.as_str()),
        ("DELETE", "/api/v2/channel-roles/ch9")
    );
    assert_eq!(
        (reqs[3].0.as_str(), reqs[3].1.as_str()),
        ("PATCH", "/api/v2/channel-roles/sync/ch9")
    );
    assert_eq!(reqs[3].3, b"");
    assert!(
        reqs[4]
            .1
            .starts_with("/api/v3/guild/user-list?guild_id=g1&page=1&page_size=20&search=")
    );
}

#[tokio::test]
async fn kook_v2_error_parses_object_message_and_error_fallback() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let replies = [
            (
                "400 Bad Request",
                r#"{"code":40000,"message":{"default_layout":"Default Layout的值不正确"},"error":""}"#,
            ),
            (
                "400 Bad Request",
                r#"{"code":40001,"message":"","error":"可能缺少必要的参数或参数类型错误"}"#,
            ),
            (
                "403 Forbidden",
                r#"{"code":403,"message":"无权操作","error":"无权操作"}"#,
            ),
        ];
        for (status, body) in replies {
            let (mut sock, _) = listener.accept().await.unwrap();
            let _ = read_http_request(&mut sock).await;
            let resp = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let api = Api::with_base_url_for_test(format!("http://{addr}"), Some("tok".into())).unwrap();
    let e1 = api
        .update_channel(&KookChannelUpdateReq {
            channel_id: "ch1".into(),
            default_layout: Some(3),
            ..KookChannelUpdateReq::default()
        })
        .await
        .unwrap_err();
    assert!(
        matches!(e1, AppError::Api { code: 40000, ref message } if message == "Default Layout的值不正确")
    );

    let e2 = api.channel_detail("ch1").await.unwrap_err();
    assert!(
        matches!(e2, AppError::Api { code: 40001, ref message } if message == "可能缺少必要的参数或参数类型错误")
    );

    let e3 = api.sort_channel("ch1", 1, None, None).await.unwrap_err();
    assert!(matches!(e3, AppError::Api { code: 403, ref message } if message == "无权操作"));

    server.await.unwrap();
}

#[test]
fn invalidate_guild_view_is_safe_on_empty_and_non_empty_guild_id() {
    super::invalidate_guild_view("");
    super::invalidate_guild_view("g-test");
}

#[tokio::test]
async fn kook_private_channel_create_rolls_back_with_delete_on_failure() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let sink = captured.clone();

    let server = tokio::spawn(async move {
        let replies = [
            (
                "200 OK",
                r#"{"id":"ch-rb","guild_id":"g1","name":"私密失败","type":1,"is_category":0}"#,
            ),
            ("403 Forbidden", r#"{"code":403,"message":"无权操作"}"#),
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

    let api = Api::with_base_url_for_test(format!("http://{addr}"), Some("tok".into())).unwrap();
    let err = api
        .create_channel(&KookChannelCreateReq {
            guild_id: "g1".into(),
            name: "私密失败".into(),
            is_category: false,
            channel_type: Some(1),
            parent_id: None,
            topic: None,
            slow_mode: None,
            slow_mode_reply: None,
            default_layout: None,
            sort_order: None,
            limit_amount: None,
            voice_quality: None,
            password: None,
            private: true,
            private_role_ids: vec![77],
            private_user_ids: Vec::new(),
        })
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::Api { code: 403, .. }));
    server.await.unwrap();

    let reqs = captured.lock().unwrap();
    assert_eq!(reqs.len(), 3);
    assert_eq!(
        (reqs[0].0.as_str(), reqs[0].1.as_str()),
        ("POST", "/api/v2/channels")
    );
    assert_eq!(
        (reqs[1].0.as_str(), reqs[1].1.as_str()),
        ("POST", "/api/v2/channel-roles")
    );
    assert_eq!(
        (reqs[2].0.as_str(), reqs[2].1.as_str()),
        ("DELETE", "/api/v2/channels/ch-rb")
    );
}

#[tokio::test]
async fn kook_voice_password_create_and_update_send_has_password_and_track_overwrite_fields() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::new()));
    let sink = captured.clone();

    let server = tokio::spawn(async move {
        let replies = [
            (
                "200 OK",
                r#"{"id":"v1","guild_id":"g1","name":"开黑","type":2,"is_category":0,"has_password":true,"permission_overwrites":[],"permission_users":[]}"#,
            ),
            (
                "200 OK",
                r#"{"id":"v1","guild_id":"g1","name":"开黑","type":2,"is_category":0,"has_password":true}"#,
            ),
            (
                "200 OK",
                r#"{"id":"v1","guild_id":"g1","name":"开黑","type":2,"is_category":0,"has_password":false,"permission_overwrites":[]}"#,
            ),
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

    let api = Api::with_base_url_for_test(format!("http://{addr}"), Some("tok".into())).unwrap();
    let created = api
        .create_channel(&KookChannelCreateReq {
            guild_id: "g1".into(),
            name: "开黑".into(),
            is_category: false,
            channel_type: Some(2),
            parent_id: None,
            topic: None,
            slow_mode: None,
            slow_mode_reply: None,
            default_layout: None,
            sort_order: None,
            limit_amount: None,
            voice_quality: None,
            password: Some("1234".into()),
            private: false,
            private_role_ids: Vec::new(),
            private_user_ids: Vec::new(),
        })
        .await
        .unwrap();
    assert!(created.has_password);
    assert!(created.has_overwrites_field && created.has_user_overwrites_field);

    let set_pw = api
        .update_channel(&KookChannelUpdateReq {
            channel_id: "v1".into(),
            guild_id: Some("g1".into()),
            password: Some("5678".into()),
            ..KookChannelUpdateReq::default()
        })
        .await
        .unwrap();
    assert!(!set_pw.has_overwrites_field && !set_pw.has_user_overwrites_field);

    let clr_pw = api
        .update_channel(&KookChannelUpdateReq {
            channel_id: "v1".into(),
            guild_id: Some("g1".into()),
            password: Some(String::new()),
            ..KookChannelUpdateReq::default()
        })
        .await
        .unwrap();
    assert!(!clr_pw.has_password);
    assert!(clr_pw.has_overwrites_field && !clr_pw.has_user_overwrites_field);
    server.await.unwrap();

    let reqs = captured.lock().unwrap();
    let b0: Value = serde_json::from_slice(&reqs[0].3).unwrap();
    assert_eq!(b0["has_password"], json!(true));
    assert_eq!(b0["password"], json!("1234"));
    let b1: Value = serde_json::from_slice(&reqs[1].3).unwrap();
    assert_eq!(b1, json!({"has_password": true, "password": "5678"}));
    let b2: Value = serde_json::from_slice(&reqs[2].3).unwrap();
    assert_eq!(b2, json!({"has_password": false, "password": ""}));
}
