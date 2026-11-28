use std::sync::Mutex;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::super::{ActivityKind, Platform};
use super::profile::{
    build_oopz_profile, fetch_oopz_profile_with_api, fetch_oopz_profile_with_api_and_cache,
};
use crate::commands::{AppState, expire_oopz};
use crate::error::AppError;
use crate::oopz::api::OopzApi;
use crate::oopz::auth::{OopzCredential, OopzSession};
use crate::oopz::cache::{CachedPerson, OopzCache};

#[test]
fn filters_default_banner_and_parses_roles_owner_and_activity() {
    let person = json!({
        "uid": "u-main",
        "pid": "871355211",
        "userCommonId": "871355211",
        "name": "千早爱音",
        "avatar": "https://usercdn.oopz.cn/person/avatar/a.webp",
        "banner": "https://usercdn.oopz.cn/person/banner/b.webp?sign=abc",
        "online": true,
        "introduction": "你好",
        "status": "ENABLED",
        "personType": "PERSON",
        "isRobot": false,
        "ipAddress": "江苏",
        "playingState": "",
        "playingTime": 131,
        "musicState": "网易云音乐",
        "songState": "CHUCK THE MONEY",
        "displayType": "MUSIC"
    });
    let area = json!({
        "list": [
            { "roleID": 2, "name": "管理员", "sort": 98 },
            { "roleID": 2, "name": "重复管理员", "sort": 50 },
            { "roleID": 1, "name": "域主", "sort": 99999 }
        ]
    });
    let p = build_oopz_profile(
        "u-main",
        Some("area-1"),
        &person,
        Some(&area),
        "爱音".into(),
    )
    .unwrap();
    assert_eq!(p.platform, Platform::Oopz);
    assert_eq!(p.nickname, "爱音");
    assert_eq!(p.public_id, "871355211");
    assert_eq!(
        p.banner,
        "https://usercdn.oopz.cn/person/banner/b.webp?sign=abc"
    );
    assert_eq!(p.bio, "你好");
    assert_eq!(p.region, "江苏");
    let act = p.activity.unwrap();
    assert_eq!(act.kind, ActivityKind::Music);
    assert_eq!(act.name, "CHUCK THE MONEY");
    assert_eq!(act.detail, "网易云音乐");
    assert_eq!(
        act.icon,
        "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/cloudmusic.4e0b89baa9b4d7f6.png"
    );
    assert_eq!(act.elapsed, "已持续 2 分钟");
    let g = p.guild.unwrap();
    assert!(g.is_owner);
    assert_eq!(g.role_ids, vec![1, 2]);
    assert_eq!(g.roles[0].name, "域主");

    let default_banner_person = json!({
        "uid": "u-alt",
        "pid": "",
        "userCommonId": "250388284",
        "name": "dm",
        "banner": "https://usercdn.oopz.cn/default/user_default_background_v4.webp?sign=x",
        "online": false,
        "personType": "SERVICE",
        "status": "DELETED"
    });
    let alt =
        build_oopz_profile("u-alt", None, &default_banner_person, None, String::new()).unwrap();
    assert_eq!(alt.banner, "");
    assert_eq!(alt.public_id, "250388284");
    assert!(alt.system);
    assert!(alt.deleted);
    assert!(alt.activity.is_none());
}

#[test]
fn rejects_null_person_detail() {
    let err = build_oopz_profile("missing", None, &Value::Null, None, String::new()).unwrap_err();
    assert_eq!(err.to_string(), "未找到该用户");
}

#[test]
fn owner_requires_sort_threshold_and_non_https_urls_are_filtered() {
    let person = json!({
        "uid": "u-check",
        "pid": "1001",
        "name": "测试者",
        "avatar": "http://usercdn.oopz.cn/a.webp",
        "banner": "http://usercdn.oopz.cn/b.webp",
        "online": true,
        "displayType": "GAME",
        "playingState": "某游戏",
        "playingGameImage": "http://usercdn.oopz.cn/g.webp"
    });
    let fake_owner_area = json!({
        "list": [{ "roleID": 3, "name": "域主", "sort": 10 }]
    });
    let fake = build_oopz_profile(
        "u-check",
        Some("area-1"),
        &person,
        Some(&fake_owner_area),
        String::new(),
    )
    .unwrap();
    assert!(!fake.guild.unwrap().is_owner);
    assert_eq!(fake.avatar, "");
    assert_eq!(fake.banner, "");
    assert_eq!(fake.activity.unwrap().icon, "");

    let renamed_owner_area = json!({
        "list": [{ "roleID": 1, "name": "老大", "sort": 99999 }]
    });
    let renamed = build_oopz_profile(
        "u-check",
        Some("area-1"),
        &person,
        Some(&renamed_owner_area),
        String::new(),
    )
    .unwrap();
    assert!(renamed.guild.unwrap().is_owner);

    let no_area_detail =
        build_oopz_profile("u-check", Some("area-1"), &person, None, "域内昵称".into()).unwrap();
    assert!(no_area_detail.guild.is_none());
}

async fn serve_req(
    listener: &tokio::net::TcpListener,
    handler: impl Fn(&str) -> (&'static str, String),
) -> String {
    let (mut sock, _) = listener.accept().await.unwrap();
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
    let (status, body) = handler(&path);
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    sock.write_all(resp.as_bytes()).await.unwrap();
    path
}

#[tokio::test]
async fn degrades_area_errors_and_handles_null_data_and_unauthorized() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for _ in 0..6 {
            let _ = serve_req(&listener, |path| {
                if path.contains("uid=missing") {
                    ("200 OK", r#"{"status":true,"code":"200","data":null}"#.into())
                } else if path.contains("uid=unauth") {
                    (
                        "401 Unauthorized",
                        r#"{"status":false,"code":"401","message":"expired"}"#.into(),
                    )
                } else if path.contains("uid=u2") {
                    (
                        "200 OK",
                        r#"{"status":true,"code":"200","data":{"uid":"u2","pid":"360","userCommonId":"","name":"二号","online":false}}"#
                            .into(),
                    )
                } else if path.starts_with("/area/v3/userDetail") {
                    ("500 Internal Server Error", r#"{"status":false}"#.into())
                } else if path.starts_with("/area/v2/getUserAreaNicknames") {
                    (
                        "200 OK",
                        r#"{"status":true,"code":"200","data":{"nicknames":{"u1":"域内名"}}}"#
                            .into(),
                    )
                } else {
                    (
                        "200 OK",
                        r#"{"status":true,"code":"200","data":{"uid":"u1","pid":"250","userCommonId":"RAW-CID-99","name":"原名","online":false}}"#
                            .into(),
                    )
                }
            })
            .await;
        }
    });

    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        "dev-1".into(),
        Some(("me".into(), "sig".into())),
    )
    .unwrap();

    let cache = OopzCache::default();
    let p = fetch_oopz_profile_with_api_and_cache(&api, Some(&cache), "u1", Some("area-1"))
        .await
        .unwrap();
    assert_eq!(p.username, "原名");
    assert_eq!(p.nickname, "域内名");
    assert!(p.guild.is_none());
    let cached_u1 = cache.person("u1").unwrap();
    assert_eq!(cached_u1.name, "原名");
    assert_eq!(cached_u1.pid, "250");
    assert_eq!(cached_u1.common_id, "RAW-CID-99");

    let p2 = fetch_oopz_profile_with_api_and_cache(&api, Some(&cache), "u2", None)
        .await
        .unwrap();
    assert_eq!(p2.username, "二号");
    let cached_u2 = cache.person("u2").unwrap();
    assert_eq!(cached_u2.pid, "360");
    assert_eq!(cached_u2.common_id, "360");

    let err_null = fetch_oopz_profile_with_api(&api, "missing", None)
        .await
        .unwrap_err();
    assert_eq!(err_null.to_string(), "未找到该用户");

    let cred = OopzCredential {
        uid: "me".into(),
        signature: "sig".into(),
        device_id: "dev-1".into(),
        ..Default::default()
    };
    let state = Mutex::new(AppState {
        oopz: Some(OopzSession { cred: cred.clone() }),
        active_platform: Some(Platform::Oopz),
        ..AppState::default()
    });
    let err_unauth = fetch_oopz_profile_with_api(&api, "unauth", None)
        .await
        .unwrap_err();
    assert!(matches!(err_unauth, AppError::Unauthorized(_)));
    assert!(expire_oopz(&state, &cred.uid, &cred.signature));
    assert!(state.lock().unwrap().oopz.is_none());

    server.await.unwrap();
}

#[tokio::test]
async fn cache_writeback_inserts_username_when_missing_and_backfills_without_overwriting_existing()
{
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for _ in 0..6 {
            let _ = serve_req(&listener, |path| {
                if path.starts_with("/area/v3/userDetail") {
                    ("200 OK", r#"{"status":true,"code":"200","data":{"list":[]}}"#.into())
                } else if path.starts_with("/area/v2/getUserAreaNicknames") {
                    (
                        "200 OK",
                        r#"{"status":true,"code":"200","data":{"nicknames":{"u-new":"新建域昵称","u-exist":"新域昵称"}}}"#
                            .into(),
                    )
                } else if path.contains("uid=u-new") {
                    (
                        "200 OK",
                        r#"{"status":true,"code":"200","data":{"uid":"u-new","pid":"501","userCommonId":"CID-501","name":"新用户原名","avatar":"https://usercdn.oopz.cn/new.webp","online":true}}"#
                            .into(),
                    )
                } else {
                    (
                        "200 OK",
                        r#"{"status":true,"code":"200","data":{"uid":"u-exist","pid":"601","userCommonId":"CID-601","name":"已有用户原名","avatar":"https://usercdn.oopz.cn/exist.webp","online":true}}"#
                            .into(),
                    )
                }
            })
            .await;
        }
    });

    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        "dev-2".into(),
        Some(("me".into(), "sig".into())),
    )
    .unwrap();

    let cache = OopzCache::default();
    let p_new = fetch_oopz_profile_with_api_and_cache(&api, Some(&cache), "u-new", Some("area-1"))
        .await
        .unwrap();
    assert_eq!(p_new.username, "新用户原名");
    assert_eq!(p_new.nickname, "新建域昵称");
    let cached_new = cache.person("u-new").unwrap();
    assert_eq!(cached_new.name, "新用户原名");
    assert_eq!(cached_new.pid, "501");
    assert_eq!(cached_new.common_id, "CID-501");
    assert_eq!(cached_new.avatar, "https://usercdn.oopz.cn/new.webp");

    cache.remember_person(CachedPerson {
        uid: "u-exist".into(),
        pid: String::new(),
        common_id: String::new(),
        name: "域内昵称".into(),
        avatar: String::new(),
        bot: false,
        system: false,
    });
    let p_exist =
        fetch_oopz_profile_with_api_and_cache(&api, Some(&cache), "u-exist", Some("area-1"))
            .await
            .unwrap();
    assert_eq!(p_exist.username, "已有用户原名");
    assert_eq!(p_exist.nickname, "新域昵称");
    let cached_exist = cache.person("u-exist").unwrap();
    assert_eq!(cached_exist.name, "域内昵称");
    assert_eq!(cached_exist.pid, "601");
    assert_eq!(cached_exist.common_id, "CID-601");
    assert_eq!(cached_exist.avatar, "https://usercdn.oopz.cn/exist.webp");
    #[cfg(windows)]
    {
        assert_eq!(cache.uid_for_common("CID-601").as_deref(), Some("u-exist"));
        assert_eq!(cache.uid_for_common("601").as_deref(), Some("u-exist"));
    }

    cache.remember_person_missing(CachedPerson {
        uid: "u-exist".into(),
        pid: "999".into(),
        common_id: "CID-999".into(),
        name: "另一名字".into(),
        avatar: "https://usercdn.oopz.cn/other.webp".into(),
        bot: false,
        system: false,
    });
    let still_exist = cache.person("u-exist").unwrap();
    assert_eq!(still_exist.name, "域内昵称");
    assert_eq!(still_exist.pid, "601");
    assert_eq!(still_exist.common_id, "CID-601");
    assert_eq!(still_exist.avatar, "https://usercdn.oopz.cn/exist.webp");

    server.await.unwrap();
}

#[test]
fn maps_oopz_music_state_to_platform_logo_and_falls_back_empty() {
    let cases = [
        (
            "网易云音乐",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/cloudmusic.4e0b89baa9b4d7f6.png",
        ),
        (
            "QQ音乐",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/qqmusic.3ae963eef7371b5a.png",
        ),
        (
            " qq音乐 ",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/qqmusic.3ae963eef7371b5a.png",
        ),
        (
            "酷狗音乐",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/kugou.57f67a0e3a3ca1c9.png",
        ),
        (
            "酷我音乐",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/kwmusic.89b40e8d38a3d6c6.png",
        ),
        (
            "汽水音乐",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/sodamusic.87a4a597630d64a7.png",
        ),
        (
            "Apple Music",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/apple.779cb95847d3747b.png",
        ),
        (
            "Spotify",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/spotify.2a20df1b3e91ef78.png",
        ),
        (
            "iTunes",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/apple.779cb95847d3747b.png",
        ),
        ("未知播放器", ""),
        ("", ""),
    ];
    for (music_state, expected) in cases {
        let person = json!({
            "uid": "u-music",
            "name": "听歌",
            "online": true,
            "displayType": "MUSIC",
            "musicState": music_state,
            "songState": "测试曲目"
        });
        let p = build_oopz_profile("u-music", None, &person, None, String::new()).unwrap();
        let act = p.activity.unwrap();
        assert_eq!(act.kind, ActivityKind::Music);
        assert_eq!(act.icon, expected, "music_state={music_state}");
    }
}
