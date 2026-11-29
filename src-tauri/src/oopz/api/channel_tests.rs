use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::super::cache::{CachedPerson, OopzCache};
use super::{OopzApi, OopzChannelCreateReq, OopzChannelDragGroup, OopzChannelSettingEdit};

async fn read_req(sock: &mut tokio::net::TcpStream) -> (String, String, Option<Value>) {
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
    let req_line = head.lines().next().unwrap_or("");
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_owned();
    let path = parts.next().unwrap_or("").to_owned();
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
    let body = if content_len > 0 {
        Some(serde_json::from_slice(&buf[header_end..header_end + content_len]).unwrap())
    } else {
        None
    };
    (method, path, body)
}

async fn write_ok(sock: &mut tokio::net::TcpStream, body: &str) {
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    sock.write_all(resp.as_bytes()).await.unwrap();
}

fn sample_crud_replies() -> [String; 10] {
    [
        json!({"status": true, "code": "SCC.001.00012", "data": "g1"}).to_string(),
        json!({"status": true, "code": "SCC.001.00005", "data": true}).to_string(),
        json!({"status": true, "code": "200", "data": [{"id": "g-sys", "name": "无分类", "sort": 0, "system": true, "channels": []}]}).to_string(),
        json!({"status": true, "code": "200", "data": true}).to_string(),
        json!({"status": true, "code": "SCC.001.00011", "data": {"id": "ch-v1"}}).to_string(),
        json!({"status": true, "code": "SCC.001.00015", "data": "ch-copy"}).to_string(),
        json!({"status": true, "code": "200", "data": null}).to_string(),
        json!({"status": true, "code": "200", "data": null}).to_string(),
        json!({"status": true, "code": "SCC.001.00016", "data": true}).to_string(),
        json!({"status": true, "code": "SCC.001.00014", "data": true}).to_string(),
    ]
}

fn sample_article_setting(secret: bool, roles: &[i64], members: &[&str]) -> String {
    json!({
        "status": true,
        "code": "200",
        "data": {
            "channel": "ch-art",
            "areaId": "",
            "groupId": "g1",
            "name": "原帖名",
            "type": "ARTICLE",
            "memberPublic": false,
            "voiceControlEnabled": false,
            "textControlEnabled": false,
            "articleControlEnabled": true,
            "voiceRoles": [],
            "textRoles": [],
            "articleRoles": [100],
            "textGapSecond": 0,
            "articleGapSecond": 30,
            "commentGapSecond": 60,
            "voiceQuality": "64k",
            "voiceDelay": "LOW",
            "maxMember": 2_147_483_647,
            "secret": secret,
            "accessControlEnabled": secret,
            "accessibleRoles": roles,
            "accessibleMembers": members,
            "hasPassword": false,
            "password": ""
        }
    })
    .to_string()
}

fn mock_setting_reply(path: &str, info_hits: usize) -> String {
    if path.starts_with("/area/v3/channel/setting/info") {
        if info_hits == 0 {
            sample_article_setting(false, &[100], &["u-cached"])
        } else {
            sample_article_setting(true, &[100, 101], &["u-cached", "u-miss"])
        }
    } else if path == "/area/v3/channel/setting/edit" {
        json!({"status": true, "code": "SCC.001.00005", "data": true}).to_string()
    } else if path == "/client/v1/person/v1/personInfos" {
        json!({"status": true, "code": "200", "data": [{"uid": "u-miss", "pid": "202", "name": "新成员", "avatar": "https://a"}]}).to_string()
    } else if path == "/area/v2/getUserAreaNicknames" {
        json!({"status": true, "code": "200", "data": {"nicknames": {"u-miss": "域内名"}}})
            .to_string()
    } else {
        json!({"status": true, "code": "200", "data": {"members": [{"uid": "u-s1", "name": "搜索者", "nickName": "昵称", "pid": "303", "avatar": "https://s"}]}}).to_string()
    }
}

#[tokio::test]
async fn oopz_group_and_channel_crud_lock_system_group_and_validate_inputs() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::<(String, String, Option<Value>)>::new()));
    let sink = captured.clone();

    let server = tokio::spawn(async move {
        for body in sample_crud_replies() {
            let (mut sock, _) = listener.accept().await.unwrap();
            let req = read_req(&mut sock).await;
            sink.lock().unwrap().push(req);
            write_ok(&mut sock, &body).await;
        }
    });

    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        "dev-1".into(),
        Some(("u1".into(), "sig".into())),
    )
    .unwrap();
    let cache = OopzCache::default();

    assert_eq!(api.create_group("a1", "新分组").await.unwrap(), "g1");
    api.rename_group("a1", "g1", "改名").await.unwrap();
    api.drag_groups(&cache, "a1", &["g2".into(), "g-sys".into(), "g1".into()])
        .await
        .unwrap();
    assert_eq!(cache.system_group("a1").as_deref(), Some("g-sys"));

    let bad_kind = OopzChannelCreateReq {
        area: "a1".into(),
        name: "坏类型".into(),
        channel_type: "RADIO".into(),
        group_id: None,
        max_member: None,
    };
    assert!(api.create_channel(&cache, &bad_kind).await.is_err());
    let bad_limit = OopzChannelCreateReq {
        area: "a1".into(),
        name: "超限".into(),
        channel_type: "VOICE".into(),
        group_id: None,
        max_member: Some(101),
    };
    assert!(api.create_channel(&cache, &bad_limit).await.is_err());

    let create_req = OopzChannelCreateReq {
        area: "a1".into(),
        name: "开黑".into(),
        channel_type: "voice".into(),
        group_id: None,
        max_member: None,
    };
    assert_eq!(
        api.create_channel(&cache, &create_req).await.unwrap(),
        "ch-v1"
    );
    assert_eq!(
        api.copy_channel("a1", "ch-v1", "副本").await.unwrap(),
        "ch-copy"
    );
    api.drag_channel(&cache, "a1", None, "ch-v1", &["ch-v1".into()])
        .await
        .unwrap();
    let batch = [OopzChannelDragGroup {
        group_id: String::new(),
        channels: vec!["ch-v1".into()],
    }];
    api.drag_channels_batch(&cache, "a1", &batch).await.unwrap();
    api.delete_channel("a1", "ch-copy").await.unwrap();
    api.delete_group("a1", "g1").await.unwrap();

    server.await.unwrap();
    let reqs = captured.lock().unwrap();
    assert_eq!(reqs.len(), 10);
    assert_eq!(
        reqs[3].2,
        Some(json!({"area": "a1", "groups": ["g-sys", "g2", "g1"]}))
    );
    assert_eq!(
        reqs[4].2,
        Some(
            json!({"area": "a1", "name": "开黑", "group": "g-sys", "secret": false, "type": "VOICE", "vender": "TR", "maxMember": 50})
        )
    );
    assert_eq!(
        reqs[6].2,
        Some(json!({"area": "a1", "group": "g-sys", "channel": "ch-v1", "channels": ["ch-v1"]}))
    );
    assert_eq!(
        reqs[7].2,
        Some(json!({"area": "a1", "groups": [{"groupId": "g-sys", "channels": ["ch-v1"]}]}))
    );
    assert_eq!(
        reqs[8].1,
        "/client/v1/area/v1/channel/v1/delete?channel=ch-copy&area=a1"
    );
    assert_eq!(
        reqs[9].1,
        "/client/v1/area/v1/group/v1/delete?id=g1&area=a1"
    );
}

#[tokio::test]
async fn oopz_setting_edit_merges_fields_maps_accessible_and_hydrates_members() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = Arc::new(Mutex::new(Vec::<(String, String, Option<Value>)>::new()));
    let sink = captured.clone();

    let server = tokio::spawn(async move {
        let mut info_hits = 0usize;
        for _ in 0..6 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let req = read_req(&mut sock).await;
            let body = mock_setting_reply(&req.1, info_hits);
            if req.1.starts_with("/area/v3/channel/setting/info") {
                info_hits += 1;
            }
            sink.lock().unwrap().push(req);
            write_ok(&mut sock, &body).await;
        }
    });

    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        "dev-1".into(),
        Some(("u1".into(), "sig".into())),
    )
    .unwrap();
    let cache = OopzCache::default();
    cache.remember_person(CachedPerson {
        uid: "u-cached".into(),
        pid: "101".into(),
        common_id: "101".into(),
        name: "已缓存".into(),
        avatar: "https://c".into(),
        bot: false,
        system: false,
    });

    let req = OopzChannelSettingEdit {
        area: "a1".into(),
        channel: "ch-art".into(),
        access_control_enabled: Some(true),
        accessible_roles: Some(vec![100, 101]),
        accessible_members: Some(vec!["u-cached".into(), "u-miss".into()]),
        ..OopzChannelSettingEdit::default()
    };
    let edited = api.channel_setting_edit(&cache, &req).await.unwrap();
    assert!(edited.secret && edited.access_control_enabled);
    assert_eq!(edited.accessible_member_items.len(), 2);
    assert_eq!(edited.accessible_member_items[0].name, "已缓存");
    assert_eq!(edited.accessible_member_items[1].name, "新成员");
    assert_eq!(edited.accessible_member_items[1].nickname, "域内名");

    let searched = api
        .search_private_members(&cache, "a1", "搜索", 1)
        .await
        .unwrap();
    assert_eq!(searched.len(), 1);
    assert_eq!(
        (searched[0].uid.as_str(), searched[0].nickname.as_str()),
        ("u-s1", "昵称")
    );

    server.await.unwrap();
    let reqs = captured.lock().unwrap();
    let edit_body = reqs
        .iter()
        .find(|(_, p, _)| p == "/area/v3/channel/setting/edit")
        .unwrap()
        .2
        .as_ref()
        .unwrap();
    assert_eq!(edit_body["name"], "原帖名");
    assert_eq!(edit_body["articleGapSecond"], 30);
    assert_eq!(edit_body["commentGapSecond"], 60);
    assert_eq!(edit_body["articleRoles"], json!([100]));
    assert_eq!(edit_body["accessible"], json!([100, 101]));
    assert_eq!(edit_body["secret"], true);
    assert!(edit_body.get("accessibleRoles").is_none());
}

fn sample_voice_setting(
    has_password: bool,
    password: &str,
) -> super::channel_setting::OopzChannelSetting {
    super::channel_setting::OopzChannelSetting {
        channel: "v1".into(),
        area_id: "a1".into(),
        group_id: "g1".into(),
        name: "语音".into(),
        channel_type: "VOICE".into(),
        member_public: true,
        voice_control_enabled: false,
        text_control_enabled: false,
        article_control_enabled: false,
        voice_roles: Vec::new(),
        text_roles: Vec::new(),
        article_roles: Vec::new(),
        text_gap_second: 0,
        article_gap_second: 0,
        comment_gap_second: 0,
        voice_quality: "64k".into(),
        voice_delay: "LOW".into(),
        max_member: 50,
        secret: has_password,
        access_control_enabled: false,
        accessible_roles: Vec::new(),
        accessible_members: Vec::new(),
        accessible_member_items: Vec::new(),
        has_password,
        password: password.into(),
    }
}

#[test]
fn build_edit_payload_enforces_secret_invariant_and_clears_disabled_password() {
    use super::channel_setting::build_edit_payload;

    let cur = sample_voice_setting(true, "1234");
    let with_pw = build_edit_payload(
        &OopzChannelSettingEdit {
            area: "a1".into(),
            channel: "v1".into(),
            access_control_enabled: Some(false),
            has_password: Some(true),
            password: Some("9876".into()),
            ..OopzChannelSettingEdit::default()
        },
        &cur,
    );
    assert_eq!(with_pw["secret"], true);
    assert_eq!(with_pw["hasPassword"], true);
    assert_eq!(with_pw["password"], "9876");

    let cleared = build_edit_payload(
        &OopzChannelSettingEdit {
            area: "a1".into(),
            channel: "v1".into(),
            access_control_enabled: Some(false),
            has_password: Some(false),
            ..OopzChannelSettingEdit::default()
        },
        &cur,
    );
    assert_eq!(cleared["secret"], false);
    assert_eq!(cleared["hasPassword"], false);
    assert_eq!(cleared["password"], "");
}

#[tokio::test]
async fn oopz_name_length_and_system_group_precedence_are_enforced() {
    use super::channel::find_system_group_id;

    let api = OopzApi::with_base_url_for_test(
        "http://127.0.0.1:9".into(),
        "dev-1".into(),
        Some(("u1".into(), "sig".into())),
    )
    .unwrap();
    let cache = OopzCache::default();
    let too_long = "一".repeat(21);
    assert!(api.create_group("a1", &too_long).await.is_err());
    assert!(api.rename_group("a1", "g1", &too_long).await.is_err());
    assert!(api.copy_channel("a1", "c1", &too_long).await.is_err());
    assert!(
        api.create_channel(
            &cache,
            &OopzChannelCreateReq {
                area: "a1".into(),
                name: too_long,
                channel_type: "TEXT".into(),
                group_id: Some("g1".into()),
                max_member: None,
            }
        )
        .await
        .is_err()
    );

    let with_system = json!([
        {"id": "g-custom", "name": "无分类", "system": false},
        {"id": "g-sys", "name": "无分类", "system": true}
    ]);
    assert_eq!(find_system_group_id(&with_system).as_deref(), Some("g-sys"));
    let fallback_only = json!([
        {"id": "g-first", "name": "无分类"},
        {"id": "g-second", "name": "无分类"}
    ]);
    assert_eq!(
        find_system_group_id(&fallback_only).as_deref(),
        Some("g-first")
    );
}

#[test]
fn oopz_setting_edit_validates_name_len_and_voice_password_rules() {
    use super::channel_setting::validate_edit_req;

    let edit =
        |name: Option<String>, has_pw: Option<bool>, pw: Option<&str>| OopzChannelSettingEdit {
            area: "a1".into(),
            channel: "v1".into(),
            name,
            has_password: has_pw,
            password: pw.map(str::to_owned),
            ..OopzChannelSettingEdit::default()
        };

    let mut cur = sample_voice_setting(false, "");
    let ok_name = format!("  {}  ", "字".repeat(20));
    assert!(
        validate_edit_req(
            &edit(Some(ok_name), Some(true), Some("123456789012345")),
            &cur
        )
        .is_ok()
    );
    assert!(validate_edit_req(&edit(Some("一".repeat(21)), None, None), &cur).is_err());
    assert!(validate_edit_req(&edit(None, Some(true), None), &cur).is_err());
    for bad in ["", "1234567890123456", "12a4", "１２３４", "12 34"] {
        assert!(
            validate_edit_req(&edit(None, Some(true), Some(bad)), &cur).is_err(),
            "bad={bad}"
        );
    }

    cur.has_password = true;
    cur.password = "9876".into();
    assert!(validate_edit_req(&edit(Some("保留密码".into()), None, None), &cur).is_ok());
    assert!(validate_edit_req(&edit(None, Some(false), None), &cur).is_ok());

    cur.channel_type = "TEXT".into();
    cur.has_password = false;
    cur.password.clear();
    assert!(validate_edit_req(&edit(None, Some(true), Some("1234")), &cur).is_err());
}

#[tokio::test]
async fn oopz_search_private_members_hydrates_bare_uid_rows() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for _ in 0..3 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let (_, path, _) = read_req(&mut sock).await;
            let body = if path.starts_with("/area/v3/search/areaPrivateSettingMembers") {
                json!({"status": true, "code": "200", "data": {"members": [{"uid": "u_alt", "roleInfos": []}, {"uid": "u_alt", "roleInfos": []}]}})
            } else if path == "/client/v1/person/v1/personInfos" {
                json!({"status": true, "code": "200", "data": [{"uid": "u_alt", "pid": "88001", "name": "小号原名", "avatar": "https://cdn.example/alt.png"}]})
            } else {
                json!({"status": true, "code": "200", "data": {"nicknames": {"u_alt": "小号域内名"}}})
            };
            write_ok(&mut sock, &body.to_string()).await;
        }
    });

    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        "dev-1".into(),
        Some(("u1".into(), "sig".into())),
    )
    .unwrap();
    let cache = OopzCache::default();
    let found = api
        .search_private_members(&cache, "a1", "小号", 1)
        .await
        .unwrap();
    server.await.unwrap();

    assert_eq!(found.len(), 1);
    assert_eq!(found[0].uid, "u_alt");
    assert_eq!(found[0].name, "小号原名");
    assert_eq!(found[0].nickname, "小号域内名");
    assert_eq!(found[0].pid, "88001");
    assert_eq!(found[0].avatar, "https://cdn.example/alt.png");
}
