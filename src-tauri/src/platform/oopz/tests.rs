use std::sync::Mutex;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::super::{MessageContext, Platform};
use super::dm::format_dm_preview;
use super::hydrate::{MetaNeed, hydrate_message_rows, resolve_anchor, resolve_message_meta};
use super::voice::oopz_self_detail;
use crate::commands::AppState;
use crate::error::AppError;
use crate::oopz::api::OopzApi;
use crate::oopz::auth::OopzCredential;
use crate::oopz::cache::{CachedPerson, OopzCache};

#[test]
fn dm_preview_renders_image_label_for_text_type_image_messages() {
    let cache = OopzCache::default();
    cache.remember_person(CachedPerson {
        uid: "u1".into(),
        pid: "1".into(),
        common_id: "1".into(),
        name: "小千".into(),
        ..CachedPerson::default()
    });
    assert_eq!(
        format_dm_preview(
            &json!({
                "type": "TEXT",
                "content": "![IMAGEw16h16](file-key-1)"
            }),
            &cache
        ),
        "[图片]"
    );
    assert_eq!(
        format_dm_preview(
            &json!({
                "type": "TEXT",
                "content": "caption",
                "attachments": [{ "attachmentType": "IMAGE", "url": "https://cdn.oopz.cn/a.png" }]
            }),
            &cache
        ),
        "[图片] caption"
    );
    assert_eq!(
        format_dm_preview(
            &json!({
                "type": "TEXT",
                "content": "![IMAGEw16h16](k1)\n看这里 ![STICKER]('024') (met)u1(met) (met)all(met) (met)here(met)"
            }),
            &cache
        ),
        "[图片] 看这里 [贴纸] @小千 @全体成员 @在线成员"
    );
    assert_eq!(
        format_dm_preview(
            &json!({
                "type": "TEXT",
                "content": "",
                "attachments": [{ "attachmentType": "STICKER", "url": "https://stickercdn.oopz.cn/s.webp" }]
            }),
            &cache
        ),
        "[贴纸]"
    );
    assert_eq!(
        format_dm_preview(
            &json!({ "type": "text", "text": "![STICKER]('024')" }),
            &cache
        ),
        "[贴纸]"
    );
    assert_eq!(
        format_dm_preview(&json!({ "type": "IMAGE", "content": "" }), &cache),
        "[图片]"
    );
    assert_eq!(
        format_dm_preview(&json!({ "type": "TEXT", "content": "plain hello" }), &cache),
        "plain hello"
    );
    assert_eq!(
        format_dm_preview(&json!({ "type": "video", "content": "" }), &cache),
        "[视频]"
    );
    assert_eq!(
        format_dm_preview(&json!({ "type": "audio", "content": "" }), &cache),
        "[语音]"
    );
    assert_eq!(
        format_dm_preview(&json!({ "type": "file", "content": "" }), &cache),
        "[文件]"
    );
    assert_eq!(
        format_dm_preview(
            &json!({
                "type": "TEXT",
                "content": "哈\u{103200}\u{103201}\u{103202}\u{103203}\u{103204}\u{103205}\u{103206}\u{103207}\u{103208}\u{103209}\u{10320a}\u{10320b}\u{10320c}\u{10320d}\u{10320e}\u{10320f}\u{e001}\u{f0000}\u{10fffd}"
            }),
            &cache
        ),
        "哈[无语][皱眉看手机][黑人问号][爱心脸][捂嘴哭][捂脸哭][苦笑][笑喷][捂嘴笑][表情][叹气][无语流汗][疑问][暗中观察][捂脸][狗头][表情][表情][表情]"
    );
    assert_eq!(
        format_dm_preview(&json!({ "type": "TEXT", "content": "\u{10320f}" }), &cache),
        "[狗头]"
    );
}

async fn read_test_http_request(sock: &mut tokio::net::TcpStream) -> (String, String) {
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
    let body = String::from_utf8_lossy(&buf[header_end..header_end + content_len]).to_string();
    (path, body)
}

fn mock_hydrate_response(path: &str, url: &str, idx: usize) -> String {
    if path.contains("messageBefore") {
        json!({
            "status": true,
            "code": "200",
            "data": {
                "messages": [{
                    "messageId": "dm-fallback",
                    "channel": "dm-s1",
                    "person": "other-uid",
                    "target": "me-uid",
                    "timestamp": "1794813653660409"
                }]
            }
        })
        .to_string()
    } else if path.contains("gimReactions") || path.contains("imReactions") {
        r#"{"status":true,"code":"200","data":[]}"#.to_owned()
    } else if path.contains("gimMessageDetails") || path.contains("imMessageDetails") {
        json!({
            "status": true,
            "code": "200",
            "data": {
                "images": [{
                    "messageId": "m-img",
                    "rawImage": {
                        "fileKey": "k1",
                        "url": url,
                        "width": 16,
                        "height": 16,
                        "fileSize": 454,
                        "displayName": "hydrated.png",
                        "attachmentType": "IMAGE"
                    }
                }]
            }
        })
        .to_string()
    } else {
        format!(r#"{{"status":true,"code":"200","data":{{"idx":{idx}}}}}"#)
    }
}

#[tokio::test]
async fn hydrate_message_rows_fetches_text_image_details_and_resolves_dm_peer() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::<(String, String)>::new()));
    let sink = requests.clone();
    let url = "https://cdn.oopz.cn/img/hydrated.png";
    let server = tokio::spawn(async move {
        for idx in 0..3 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (path, body) = read_test_http_request(&mut sock).await;
            sink.lock().unwrap().push((path.clone(), body));
            let resp_json = mock_hydrate_response(&path, url, idx);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                resp_json.len(),
                resp_json
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        "dev-abc".into(),
        Some(("me-uid".into(), "sig-1".into())),
    )
    .unwrap();
    let cache = OopzCache::default();
    cache.remember_person(CachedPerson {
        uid: "other-uid".into(),
        pid: "100".into(),
        common_id: "100".into(),
        name: "Other".into(),
        ..CachedPerson::default()
    });
    let raw_data = json!({
        "messages": [{
            "messageId": "m-img",
            "area": "a1",
            "channel": "c1",
            "person": "other-uid",
            "timestamp": "1794813653660402",
            "type": "TEXT",
            "content": "![IMAGEw16h16](k1)",
            "attachments": []
        }]
    });
    let items = hydrate_message_rows(&api, &cache, "a1", "c1", false, "me-uid", &raw_data).await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["type"], 2);
    assert_eq!(items[0]["content"], url);
    assert_eq!(items[0]["attachments"]["type"], "image");

    let meta_ctx = MessageContext {
        channel_id: Some("dm-s1".into()),
        ..MessageContext::default()
    };
    let meta = resolve_message_meta(
        &api,
        &cache,
        "dm-fallback",
        &meta_ctx,
        true,
        "me-uid",
        MetaNeed {
            raw_ts: true,
            person: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(meta.raw_ts, "1794813653660409");
    assert_eq!(meta.target_uid, "other-uid");
    assert_eq!(meta.person, "other-uid");
    assert_eq!(
        cache.message_meta("dm-fallback").map(|m| m.person),
        Some("other-uid".into())
    );
    assert_eq!(resolve_anchor(&meta.person, "me-uid"), "other-uid");

    server.await.unwrap();
    let reqs = requests.lock().unwrap();
    let details_req = reqs
        .iter()
        .find(|(p, _)| p == "/im/session/v1/gimMessageDetails")
        .unwrap();
    let details_body: Value = serde_json::from_str(&details_req.1).unwrap();
    assert_eq!(details_body[0]["messageId"], "m-img");
    assert_eq!(details_body[0]["type"], "IMAGE");
}

#[tokio::test]
async fn resolve_message_meta_captures_uncached_channel_author_person_and_skips_when_cached() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let sink = requests.clone();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let (path, _) = read_test_http_request(&mut sock).await;
        sink.lock().unwrap().push(path);
        let resp_json = json!({
            "status": true,
            "code": "200",
            "data": {
                "messages": [{
                    "messageId": "m-chan",
                    "area": "a1",
                    "channel": "c1",
                    "person": "author-uid",
                    "timestamp": "1794813653660999"
                }]
            }
        })
        .to_string();
        let resp = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            resp_json.len(),
            resp_json
        );
        sock.write_all(resp.as_bytes()).await.unwrap();
    });

    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        "dev-abc".into(),
        Some(("me-uid".into(), "sig-1".into())),
    )
    .unwrap();
    let cache = OopzCache::default();
    let ctx = MessageContext {
        guild_id: Some("a1".into()),
        channel_id: Some("c1".into()),
        ..MessageContext::default()
    };
    let meta = resolve_message_meta(
        &api,
        &cache,
        "m-chan",
        &ctx,
        false,
        "me-uid",
        MetaNeed {
            raw_ts: false,
            person: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(meta.person, "author-uid");
    assert_eq!(resolve_anchor(&meta.person, "me-uid"), "author-uid");
    let cached = cache.message_meta("m-chan").unwrap();
    assert_eq!(cached.person, "author-uid");
    assert_eq!(cached.raw_timestamp, "1794813653660999");

    let meta_cached = resolve_message_meta(
        &api,
        &cache,
        "m-chan",
        &ctx,
        false,
        "me-uid",
        MetaNeed {
            raw_ts: false,
            person: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(meta_cached.person, "author-uid");

    server.await.unwrap();
    assert_eq!(requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn oopz_self_detail_expires_session_on_unauthorized() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let _ = read_test_http_request(&mut sock).await;
        let body = r#"{"status":false,"code":"401","message":"expired"}"#;
        let resp = format!(
            "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        sock.write_all(resp.as_bytes()).await.unwrap();
    });

    let cred = OopzCredential {
        uid: "u-exp".into(),
        signature: "sig-exp".into(),
        device_id: "dev-abc".into(),
        ..Default::default()
    };
    let state = Mutex::new(AppState {
        oopz: Some(crate::oopz::auth::OopzSession { cred: cred.clone() }),
        active_platform: Some(Platform::Oopz),
        ..AppState::default()
    });
    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        "dev-abc".into(),
        Some((cred.uid.clone(), cred.signature.clone())),
    )
    .unwrap();

    let err = oopz_self_detail(&state, &api, &cred).await.unwrap_err();
    assert!(matches!(err, AppError::Unauthorized(_)));
    assert!(state.lock().unwrap().oopz.is_none());
    server.await.unwrap();
}

#[test]
fn oopz_folder_change_payload_preserves_talkroom_and_computes_group_diffs() {
    use super::super::GuildFolderEntry;
    use super::folders::{build_change_payload, parse_change_response};
    use crate::oopz::cache::OopzSubscriptionItem;

    let prev = vec![
        OopzSubscriptionItem {
            id: "a1".into(),
            group_id: "g-old".into(),
            group_name: "旧组".into(),
            item_type: "AREA".into(),
        },
        OopzSubscriptionItem {
            id: "a2".into(),
            group_id: String::new(),
            group_name: String::new(),
            item_type: "AREA".into(),
        },
        OopzSubscriptionItem {
            id: "room-1".into(),
            group_id: "g-room".into(),
            group_name: "语音房".into(),
            item_type: "TALKROOM".into(),
        },
    ];
    let folders = vec![GuildFolderEntry {
        id: "new-123".into(),
        name: String::new(),
        color: None,
        guild_ids: vec!["a2".into(), "a1".into()],
    }];

    let (sub_list, create_group, delete_group, names) = build_change_payload(&prev, &folders);
    assert_eq!(create_group, vec!["new-123"]);
    assert_eq!(delete_group, vec!["g-old"]);
    assert_eq!(sub_list.len(), 3);
    assert_eq!(sub_list[0]["id"], "a2");
    assert_eq!(sub_list[0]["groupID"], "new-123");
    assert_eq!(sub_list[2]["id"], "room-1");
    assert_eq!(sub_list[2]["groupID"], "g-room");
    assert_eq!(sub_list[2]["itemType"], "TALKROOM");

    let resp = json!([
        { "id": "a2", "groupID": "srv-hex-1", "itemType": "AREA" },
        { "id": "a1", "groupID": "srv-hex-1", "itemType": "AREA" },
        { "id": "room-1", "groupID": "g-room", "itemType": "TALKROOM" }
    ]);
    let (subs, entries) = parse_change_response(&resp, &names).unwrap();
    assert_eq!(subs.len(), 3);
    assert_eq!(subs[2].group_name, "语音房");
    assert_eq!(
        entries,
        vec![GuildFolderEntry {
            id: "srv-hex-1".into(),
            name: String::new(),
            color: None,
            guild_ids: vec!["a2".into(), "a1".into()],
        }]
    );
}

#[test]
fn oopz_member_activity_parses_known_display_types() {
    use super::super::{ActivityKind, MemberActivity};
    use super::guild::oopz_member_activity;

    assert_eq!(
        oopz_member_activity(&json!({"displayType": "GAME", "playingState": "英雄联盟"})),
        Some(MemberActivity {
            kind: ActivityKind::Game,
            name: "英雄联盟".into(),
            detail: String::new(),
        })
    );
    assert_eq!(
        oopz_member_activity(&json!({"displayType": "MUSIC", "playingState": "夜曲"})),
        Some(MemberActivity {
            kind: ActivityKind::Music,
            name: "夜曲".into(),
            detail: String::new(),
        })
    );
    assert_eq!(
        oopz_member_activity(&json!({"displayType": "TALK_ROOM", "playingState": "开黑房"})),
        Some(MemberActivity {
            kind: ActivityKind::TalkRoom,
            name: "开黑房".into(),
            detail: String::new(),
        })
    );
    assert_eq!(
        oopz_member_activity(&json!({"displayType": "GAME", "playingState": "   "})),
        None
    );
    assert_eq!(
        oopz_member_activity(&json!({"displayType": "UNKNOWN", "playingState": "abc"})),
        None
    );
}
