use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::guild::{fetch_oopz_members_page, oopz_member_page_offsets};
use crate::oopz::api::OopzApi;
use crate::oopz::cache::OopzCache;

async fn read_request_path(sock: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut tmp = [0u8; 4096];
    loop {
        let n = sock.read(&mut tmp).await.unwrap();
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&tmp[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break;
        }
    }
    let head = String::from_utf8_lossy(&buf);
    head.lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("")
        .to_owned()
}

fn mock_members_response(path: &str) -> String {
    if path.starts_with("/area/v3/members") && path.contains("offsetStart=0") {
        json!({
            "status": true,
            "code": "200",
            "data": {
                "totalCount": 465,
                "roleCount": [
                    {"role": 4_040_650, "count": 19},
                    {"role": 4_040_715, "count": 1},
                    {"role": 0, "count": 67}
                ],
                "members": [
                    {"uid": "u1", "role": 4_040_715, "roleSort": 99_999, "online": 1, "roleStatus": 4_040_715, "playingState": "", "displayType": ""},
                    {"uid": "u2", "role": 4_040_650, "roleSort": 99, "online": 1, "roleStatus": 4_040_650, "playingState": "", "displayType": ""},
                    {"uid": "u3", "role": 0, "roleSort": 0, "online": 1, "roleStatus": 0, "playingState": "", "displayType": ""}
                ]
            }
        })
        .to_string()
    } else if path.starts_with("/area/v3/members") && path.contains("offsetStart=50") {
        json!({
            "status": true,
            "code": "200",
            "data": {
                "totalCount": 465,
                "roleCount": [
                    {"role": 0, "count": 67},
                    {"role": -1, "count": 378}
                ],
                "members": [
                    {"uid": "u4", "role": 4_040_650, "roleSort": 99, "online": 0, "roleStatus": -1, "playingState": "", "displayType": ""},
                    {"uid": "u5", "role": 4_040_650, "roleSort": 99, "online": 0, "roleStatus": 4_040_650, "playingState": "", "displayType": ""}
                ]
            }
        })
        .to_string()
    } else if path.contains("personInfos") {
        json!({
            "status": true,
            "code": "200",
            "data": [
                {"uid": "u1", "pid": "101", "userCommonId": "101", "name": "域主甲", "avatar": "", "personType": "PERSON", "isRobot": false},
                {"uid": "u2", "pid": "102", "userCommonId": "102", "name": "管理乙", "avatar": "", "personType": "ROBOT", "isRobot": false},
                {"uid": "u3", "pid": "103", "userCommonId": "103", "name": "成员丙", "avatar": "", "personType": "PERSON", "isRobot": true},
                {"uid": "u4", "pid": "104", "userCommonId": "104", "name": "离线丁", "avatar": ""},
                {"uid": "u5", "pid": "105", "userCommonId": "105", "name": "离线戊", "avatar": ""}
            ]
        })
        .to_string()
    } else {
        json!({"status": true, "code": "200", "data": {"nicknames": {}}}).to_string()
    }
}

#[test]
fn member_page_offsets_use_half_open_plus_51() {
    assert_eq!(oopz_member_page_offsets(0), (0, 51));
    assert_eq!(oopz_member_page_offsets(1), (0, 51));
    assert_eq!(oopz_member_page_offsets(2), (50, 101));
    assert_eq!(oopz_member_page_offsets(3), (100, 151));
}

#[tokio::test]
async fn members_page_parses_role_status_role_counts_and_offsets() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let paths = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = paths.clone();
    let server = tokio::spawn(async move {
        for _ in 0..6 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let path = read_request_path(&mut sock).await;
            sink.lock().unwrap().push(path.clone());
            let body = mock_members_response(&path);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        "dev-1".into(),
        Some(("me".into(), "sig".into())),
    )
    .unwrap();
    let cache = OopzCache::default();
    cache.set_area_roles("a1", &[(4_040_715, "域主".into())]);

    let p1 = fetch_oopz_members_page(&api, &cache, "a1", 1)
        .await
        .unwrap();
    assert_eq!(
        (p1.page, p1.total, p1.online, p1.offline),
        (1, 465, 87, 378)
    );
    assert_eq!(
        p1.group_counts,
        BTreeMap::from([
            ("4040650".into(), 19),
            ("4040715".into(), 1),
            ("online".into(), 67),
        ])
    );
    assert_eq!(p1.items[0].hoist_role_id, Some(4_040_715));
    assert_eq!(p1.items[0].hoist_role_name, "域主");
    assert!(!p1.items[0].mobile_online);
    assert!(!p1.items[0].bot);
    assert_eq!(p1.items[1].hoist_role_id, Some(4_040_650));
    assert_eq!(p1.items[1].hoist_role_name, "");
    assert!(p1.items[1].bot);
    assert_eq!(p1.items[2].hoist_role_id, None);
    assert!(p1.items[2].bot);

    let p2 = fetch_oopz_members_page(&api, &cache, "a1", 2)
        .await
        .unwrap();
    assert_eq!(
        (p2.page, p2.total, p2.online, p2.offline),
        (2, 465, 87, 378)
    );
    assert_eq!(
        p2.group_counts,
        BTreeMap::from([("offline".into(), 378), ("online".into(), 67)])
    );
    assert_eq!(p2.items[0].hoist_role_id, None);
    assert_eq!(p2.items[1].hoist_role_id, None);

    server.await.unwrap();
    let reqs = paths.lock().unwrap();
    assert!(
        reqs.iter()
            .any(|p| p.contains("/area/v3/members?area=a1&offsetStart=0&offsetEnd=51"))
    );
    assert!(
        reqs.iter()
            .any(|p| p.contains("/area/v3/members?area=a1&offsetStart=50&offsetEnd=101"))
    );
}

#[test]
fn parse_area_access_preserves_native_roles_and_privilege_keys_without_fake_zero_role() {
    use super::super::RoleKind;
    use super::parse::parse_area_access;

    let raw = json!({
        "id": "area-1",
        "homePageChannelId": "ch-home",
        "defaultEnterChannelId": "ch-def",
        "privateChannels": ["ch-priv"],
        "roleList": [
            { "roleID": 100, "name": "域主", "sort": 99999, "isDisplay": true, "type": 1 },
            { "roleID": 101, "name": "高级管理员", "sort": 99, "isDisplay": true, "type": 3 },
            { "roleID": 102, "name": "全体成员", "sort": 1, "isDisplay": false, "type": 2 }
        ],
        "areaRoleInfos": {
            "isOwner": false,
            "roles": [101, 102],
            "privilegeKeys": ["MANAGE_GROUP", "MANAGE_CHANNEL", "RECALL_MESSAGE"]
        }
    });
    let access = parse_area_access("area-1", &raw).unwrap();
    assert_eq!(access.guild_id, "area-1");
    assert!(!access.master);
    assert_eq!(access.everyone_role_id, 102);
    assert_eq!(access.owner_role_id, Some(100));
    assert_eq!(
        access.privilege_keys,
        vec!["MANAGE_GROUP", "MANAGE_CHANNEL", "RECALL_MESSAGE"]
    );
    assert_eq!(access.roles.len(), 3);
    assert!(access.roles.iter().all(|r| r.id != 0 && r.permissions == 0));
    assert_eq!(
        (access.roles[0].kind, access.roles[0].rank),
        (RoleKind::Owner, 99_999)
    );
    assert_eq!(
        (access.roles[1].kind, access.roles[1].rank),
        (RoleKind::Custom, 99)
    );
    assert_eq!(
        (access.roles[2].kind, access.roles[2].rank),
        (RoleKind::Everyone, 1)
    );
    assert_eq!(access.private_channels, vec!["ch-priv"]);
    assert_eq!(access.default_channel_id, "ch-def");
}

#[test]
fn parse_area_channels_applies_ayn_bucket_order_records_system_group_and_keeps_oopz_access() {
    use super::super::ChannelKind;
    use super::parse::parse_area_channels;

    let raw = json!([
        {
            "id": "g-sys",
            "name": "无分类",
            "sort": 0,
            "system": true,
            "channels": [
                { "id": "sv1", "name": "语音1", "type": "VOICE", "secret": true, "hasPassword": true, "settings": { "maxMember": 20, "voiceQuality": "128k", "voiceDelay": "LOW" } },
                { "id": "st1", "name": "主页", "type": "TEXT", "tag": "HOME_PAGE", "secret": false, "settings": { "textGapSecond": 10, "textControlEnabled": true, "textRoles": [100] } },
                { "id": "sa1", "name": "帖子", "type": "ARTICLE", "secret": true, "settings": { "articleControlEnabled": true, "articleRoles": [100], "articleGapSecond": 30, "commentGapSecond": 60 } },
                { "id": "sx1", "name": "未知", "type": "OTHER", "secret": false },
                { "id": "sv2", "name": "语音2", "type": "VOICE", "secret": false, "settings": { "maxMember": 10 } }
            ]
        },
        {
            "id": "g-1",
            "name": "自定义",
            "sort": 1,
            "system": false,
            "channels": [
                { "id": "cv1", "name": "组语音1", "type": "VOICE", "secret": false, "settings": { "voiceControlEnabled": true, "voiceRoles": [101] } },
                { "id": "ct1", "name": "组文字1", "type": "TEXT", "secret": false },
                { "id": "ca1", "name": "组帖子1", "type": "ARTICLE", "secret": false },
                { "id": "cv2", "name": "组语音2", "type": "VOICE", "secret": false }
            ]
        }
    ]);
    let (list, voice_ids, sys_gid) = parse_area_channels(&raw).unwrap();
    assert_eq!(sys_gid.as_deref(), Some("g-sys"));
    assert_eq!(voice_ids, vec!["sv1", "sv2", "cv1", "cv2"]);
    let ids: Vec<&str> = list.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "st1", "sa1", "sv1", "sv2", "sx1", "g-1", "ct1", "ca1", "cv1", "cv2"
        ]
    );
    for ch in &list {
        assert_eq!((ch.overwrites.len(), ch.user_overwrites.len()), (0, 0));
    }
    let sv1 = list.iter().find(|c| c.id == "sv1").unwrap();
    assert!(sv1.secret && sv1.has_password);
    let voice_access = sv1.oopz_access.as_ref().unwrap();
    assert!(!voice_access.access_enabled);
    assert_eq!(voice_access.voice_quality, "128k");
    assert_eq!(voice_access.voice_delay, "LOW");

    let sa1 = list.iter().find(|c| c.id == "sa1").unwrap();
    let article_access = sa1.oopz_access.as_ref().unwrap();
    assert!(article_access.access_enabled);
    assert!(article_access.article_control_enabled);
    assert_eq!(article_access.article_roles, vec![100]);
    assert_eq!(
        (
            article_access.article_gap_second,
            article_access.comment_gap_second
        ),
        (30, 60)
    );

    let g1 = list.iter().find(|c| c.id == "g-1").unwrap();
    assert_eq!(g1.kind, ChannelKind::Category);
    assert!(g1.oopz_access.is_none());
    let levels: Vec<i64> = list
        .iter()
        .filter(|c| c.parent_id.as_deref() == Some("g-1"))
        .map(|c| c.level)
        .collect();
    assert_eq!(levels, vec![0, 1, 2, 3]);
}

#[test]
fn parse_area_channels_preserves_custom_group_named_wufenlei_and_falls_back_to_first() {
    use super::super::ChannelKind;
    use super::parse::parse_area_channels;

    let with_system = json!([
        {
            "id": "g-custom-1",
            "name": "无分类",
            "sort": 0,
            "system": false,
            "channels": [{ "id": "c1", "name": "自建一", "type": "TEXT" }]
        },
        {
            "id": "g-sys",
            "name": "无分类",
            "sort": 1,
            "system": true,
            "channels": [{ "id": "s1", "name": "系统一", "type": "TEXT" }]
        },
        {
            "id": "g-custom-2",
            "name": "无分类",
            "sort": 2,
            "system": false,
            "channels": [{ "id": "c2", "name": "自建二", "type": "TEXT" }]
        }
    ]);
    let (list, _, sys_gid) = parse_area_channels(&with_system).unwrap();
    assert_eq!(sys_gid.as_deref(), Some("g-sys"));
    let g_custom_1 = list.iter().find(|c| c.id == "g-custom-1").unwrap();
    assert_eq!(g_custom_1.kind, ChannelKind::Category);
    assert_eq!(
        list.iter()
            .find(|c| c.id == "c1")
            .unwrap()
            .parent_id
            .as_deref(),
        Some("g-custom-1")
    );
    assert_eq!(list.iter().find(|c| c.id == "s1").unwrap().parent_id, None);
    let g_custom_2 = list.iter().find(|c| c.id == "g-custom-2").unwrap();
    assert_eq!(g_custom_2.kind, ChannelKind::Category);
    assert_eq!(
        list.iter()
            .find(|c| c.id == "c2")
            .unwrap()
            .parent_id
            .as_deref(),
        Some("g-custom-2")
    );

    let fallback = json!([
        {
            "id": "g-first",
            "name": "无分类",
            "sort": 0,
            "channels": [{ "id": "f1", "name": "顶层", "type": "TEXT" }]
        },
        {
            "id": "g-second",
            "name": "无分类",
            "sort": 1,
            "channels": [{ "id": "f2", "name": "分组内", "type": "TEXT" }]
        }
    ]);
    let (fb_list, _, fb_sys) = parse_area_channels(&fallback).unwrap();
    assert_eq!(fb_sys.as_deref(), Some("g-first"));
    assert!(fb_list.iter().all(|c| c.id != "g-first"));
    assert_eq!(
        fb_list.iter().find(|c| c.id == "f1").unwrap().parent_id,
        None
    );
    let second = fb_list.iter().find(|c| c.id == "g-second").unwrap();
    assert_eq!(second.kind, ChannelKind::Category);
    assert_eq!(
        fb_list
            .iter()
            .find(|c| c.id == "f2")
            .unwrap()
            .parent_id
            .as_deref(),
        Some("g-second")
    );
}
