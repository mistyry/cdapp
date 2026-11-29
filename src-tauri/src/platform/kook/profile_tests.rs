use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::super::{ActivityKind, GuildAccess, Platform, Role, RoleKind};
use super::profile::{build_kook_profile, fetch_kook_profile_with_api};
use crate::kook::api::Api;

fn sample_access() -> GuildAccess {
    GuildAccess {
        guild_id: "g1".into(),
        owner_id: "u1".into(),
        master: true,
        my_roles: Vec::new(),
        roles: vec![
            Role {
                id: 0,
                name: "@全体成员".into(),
                color: 0,
                position: 999,
                hoist: false,
                permissions: 0,
                kind: RoleKind::Everyone,
                rank: i64::MIN,
            },
            Role {
                id: 20,
                name: "文字管理".into(),
                color: 0x0075_93ff,
                position: 2,
                hoist: false,
                permissions: 0,
                kind: RoleKind::Custom,
                rank: -2,
            },
            Role {
                id: 10,
                name: "管理员".into(),
                color: 0x00fc_3c2e,
                position: 1,
                hoist: false,
                permissions: 0,
                kind: RoleKind::Custom,
                rank: -1,
            },
        ],
        private_channels: Vec::new(),
        default_channel_id: String::new(),
        everyone_role_id: 0,
        owner_role_id: None,
        privilege_keys: Vec::new(),
        system_group_id: String::new(),
    }
}

#[test]
fn merges_detail_panel_activity_and_sorted_roles() {
    let detail = json!({
        "id": "u1",
        "username": "顾晨",
        "nickname": "小顾",
        "identify_num": "7212",
        "online": true,
        "os": "iOS",
        "status": 1,
        "bot": false,
        "is_sys": false,
        "avatar": "https://img.kookapp.cn/a.png",
        "banner": "",
        "is_member": true,
        "joined_at": 1_731_665_526_000_i64,
        "roles": [0, 20, 10, 20],
        "game": {
            "id": 973_625,
            "name": "边狱公司",
            "icon": "https://img.kookapp.cn/g.png",
            "hidden": false,
            "start_time": 1_795_778_429_i64,
            "game_type": 0
        },
        "music": {
            "music_name": "忽略",
            "singer": "歌手"
        }
    });
    let panel = json!({
        "desc": "无视会员门槛的简介",
        "show_desc_switch": false,
        "banner": "https://img.kookapp.cn/banner.png",
        "joined_duration": "已加入KOOK 2年13天",
        "game": {
            "name": "边狱公司",
            "desc": "已玩918分钟"
        }
    });
    let p = build_kook_profile(
        "u1",
        Some("g1"),
        &detail,
        Some(&panel),
        Some(&sample_access()),
    )
    .unwrap();
    assert_eq!(p.platform, Platform::Kook);
    assert_eq!(p.public_id, "#7212");
    assert_eq!(p.banner, "https://img.kookapp.cn/banner.png");
    assert!(p.mobile_online);
    assert_eq!(p.bio, "无视会员门槛的简介");
    assert_eq!(p.joined_platform_text, "已加入KOOK 2年13天");
    let act = p.activity.unwrap();
    assert_eq!(act.kind, ActivityKind::Game);
    assert_eq!(act.name, "边狱公司");
    assert_eq!(act.elapsed, "已玩918分钟");
    assert_eq!(act.started_at, Some(1_795_778_429_000));
    let g = p.guild.unwrap();
    assert_eq!(g.in_guild, Some(true));
    assert!(g.is_owner);
    assert_eq!(g.role_ids, vec![20, 10]);
    assert_eq!(
        g.roles.iter().map(|r| r.id).collect::<Vec<_>>(),
        vec![10, 20]
    );
}

#[test]
fn handles_hidden_game_fallback_music_offline_and_non_member() {
    let detail_music = json!({
        "id": "u2",
        "username": "大海",
        "identify_num": "9917",
        "online": true,
        "os": "Websocket",
        "is_member": false,
        "roles": [10],
        "game": { "name": "秘密", "hidden": true },
        "music": { "music_name": "晴天", "singer": "周杰伦", "start_time": 1_795_833_463_i64 }
    });
    let p = build_kook_profile(
        "u2",
        Some("g1"),
        &detail_music,
        None,
        Some(&sample_access()),
    )
    .unwrap();
    let act = p.activity.unwrap();
    assert_eq!(act.kind, ActivityKind::Music);
    assert_eq!(act.name, "晴天");
    assert_eq!(act.detail, "周杰伦");
    let g = p.guild.unwrap();
    assert_eq!(g.in_guild, Some(false));
    assert_eq!(g.roles.len(), 0);
    assert_eq!(g.role_ids.len(), 0);
    assert!(!g.is_owner);

    let detail_offline = json!({
        "id": "u3",
        "username": "离线",
        "online": false,
        "bot": true,
        "desc": "机器人简介",
        "roles": [20],
        "music": { "music_name": "不应出现", "singer": "x" }
    });
    let off = build_kook_profile("u3", Some("g1"), &detail_offline, None, None).unwrap();
    assert!(off.activity.is_none());
    assert!(off.bot);
    assert_eq!(off.bio, "机器人简介");
    assert_eq!(off.guild.as_ref().unwrap().role_ids, vec![20]);
    assert_eq!(off.guild.as_ref().unwrap().roles.len(), 0);
}

#[test]
fn hidden_game_in_detail_suppresses_panel_game_and_filters_non_https_urls() {
    let detail_hidden_with_music = json!({
        "id": "u4",
        "username": "甲",
        "online": true,
        "avatar": "http://img.kookapp.cn/insecure.png",
        "banner": "http://img.kookapp.cn/insecure-banner.png",
        "game": { "name": "隐藏游戏", "hidden": true, "icon": "http://img.kookapp.cn/g.png" },
        "music": { "music_name": "夜曲", "singer": "周杰伦" }
    });
    let panel_visible_game = json!({
        "game": { "name": "隐藏游戏", "desc": "已玩10分钟", "icon": "https://img.kookapp.cn/g.png" }
    });
    let with_music = build_kook_profile(
        "u4",
        None,
        &detail_hidden_with_music,
        Some(&panel_visible_game),
        None,
    )
    .unwrap();
    assert_eq!(with_music.avatar, "");
    assert_eq!(with_music.banner, "");
    let act = with_music.activity.unwrap();
    assert_eq!(act.kind, ActivityKind::Music);
    assert_eq!(act.name, "夜曲");

    let detail_hidden_only = json!({
        "id": "u5",
        "username": "乙",
        "online": true,
        "game": { "name": "秘密游戏", "hidden": true }
    });
    let no_music = build_kook_profile(
        "u5",
        None,
        &detail_hidden_only,
        Some(&panel_visible_game),
        None,
    )
    .unwrap();
    assert!(no_music.activity.is_none());

    let detail_http_icon = json!({
        "id": "u6",
        "username": "丙",
        "online": true,
        "game": { "name": "普通游戏", "hidden": false, "icon": "http://img.kookapp.cn/http.png" }
    });
    let http_icon = build_kook_profile("u6", None, &detail_http_icon, None, None).unwrap();
    assert_eq!(http_icon.activity.unwrap().icon, "");
}

#[test]
fn falls_back_to_secondary_https_url_when_primary_is_invalid() {
    let detail = json!({
        "id": "u7",
        "username": "丁",
        "online": true,
        "avatar": "http://img.kookapp.cn/insecure-avatar.png",
        "banner": "javascript:alert(1)",
        "game": {
            "name": "测试游戏",
            "hidden": false,
            "icon": "http://img.kookapp.cn/insecure-icon.png"
        }
    });
    let panel = json!({
        "avatar": "https://img.kookapp.cn/safe-avatar.png",
        "banner": "https://img.kookapp.cn/safe-banner.png",
        "game": {
            "name": "测试游戏",
            "icon": "https://img.kookapp.cn/safe-icon.png"
        }
    });
    let p = build_kook_profile("u7", None, &detail, Some(&panel), None).unwrap();
    assert_eq!(p.avatar, "https://img.kookapp.cn/safe-avatar.png");
    assert_eq!(p.banner, "https://img.kookapp.cn/safe-banner.png");
    assert_eq!(
        p.activity.unwrap().icon,
        "https://img.kookapp.cn/safe-icon.png"
    );
}

async fn serve_once(
    listener: &tokio::net::TcpListener,
    handler: impl Fn(&str) -> (&'static str, String),
) -> String {
    let (mut sock, _) = listener.accept().await.unwrap();
    let mut buf = [0u8; 4096];
    let n = sock.read(&mut buf).await.unwrap();
    let head = String::from_utf8_lossy(&buf[..n]);
    let path = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("")
        .to_owned();
    let (status, body) = handler(&path);
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    sock.write_all(resp.as_bytes()).await.unwrap();
    path
}

#[tokio::test]
async fn degrades_panel_failure_and_maps_40001_not_found() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let mut paths = Vec::new();
        for _ in 0..4 {
            let p = serve_once(&listener, |path| {
                if path.contains("999") {
                    (
                        "400 Bad Request",
                        r#"{"code":40001,"message":"","data":[]}"#.into(),
                    )
                } else if path.starts_with("/api/v3/user/get-personal-panel") {
                    (
                        "500 Internal Server Error",
                        r#"{"code":500,"message":"err"}"#.into(),
                    )
                } else {
                    (
                        "200 OK",
                        r#"{"id":"100","username":"甲","nickname":"甲昵称","identify_num":"0001","online":true,"os":"Websocket","roles":[]}"#
                            .into(),
                    )
                }
            })
            .await;
            paths.push(p);
        }
        paths
    });

    let api = Api::with_base_url_for_test(format!("http://{addr}"), Some("t".into())).unwrap();
    let ok = fetch_kook_profile_with_api(&api, "100", Some("g1"), None)
        .await
        .unwrap();
    assert_eq!(ok.username, "甲");
    assert_eq!(ok.public_id, "#0001");

    let err = fetch_kook_profile_with_api(&api, "999", None, None)
        .await
        .unwrap_err();
    assert_eq!(err.to_string(), "未找到该用户");

    let paths = server.await.unwrap();
    assert!(paths.iter().all(|p| !p.contains("/api/v3/user/view")));
}

#[test]
fn preserves_bio_whitespace_and_treats_blank_as_empty() {
    let detail = json!({
        "id": "u8",
        "username": "排版",
        "online": true,
        "desc": "  详情后备\n"
    });
    let panel_formatted = json!({
        "desc": "\n  第一行\n  第二行  "
    });
    let p = build_kook_profile("u8", None, &detail, Some(&panel_formatted), None).unwrap();
    assert_eq!(p.bio, "\n  第一行\n  第二行  ");

    let panel_blank = json!({
        "desc": "  \n\t  "
    });
    let fallback = build_kook_profile("u8", None, &detail, Some(&panel_blank), None).unwrap();
    assert_eq!(fallback.bio, "  详情后备\n");

    let detail_blank = json!({
        "id": "u9",
        "username": "空白",
        "online": false,
        "desc": " \r\n\t "
    });
    let empty = build_kook_profile("u9", None, &detail_blank, Some(&panel_blank), None).unwrap();
    assert_eq!(empty.bio, "");
}

#[test]
fn maps_kook_music_software_to_platform_logo_and_falls_back_empty() {
    let cases = [
        (
            "cloudmusic",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/cloudmusic.4e0b89baa9b4d7f6.png",
        ),
        (
            " CloudMusic.exe ",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/cloudmusic.4e0b89baa9b4d7f6.png",
        ),
        (
            "qqmusic",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/qqmusic.3ae963eef7371b5a.png",
        ),
        (
            "QQMUSIC.EXE",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/qqmusic.3ae963eef7371b5a.png",
        ),
        (
            "kugou",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/kugou.57f67a0e3a3ca1c9.png",
        ),
        (
            "kwmusic",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/kwmusic.89b40e8d38a3d6c6.png",
        ),
        (
            "kuwo.exe",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/kwmusic.89b40e8d38a3d6c6.png",
        ),
        (
            "sodamusic",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/sodamusic.87a4a597630d64a7.png",
        ),
        (
            "Spotify",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/spotify.2a20df1b3e91ef78.png",
        ),
        (
            "itunes",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/apple.779cb95847d3747b.png",
        ),
        (
            "iTunes.exe",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/apple.779cb95847d3747b.png",
        ),
        (
            "applemusic",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/apple.779cb95847d3747b.png",
        ),
        (
            "Apple Music",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/apple.779cb95847d3747b.png",
        ),
        (
            "xiamipc",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/xiamipc.012ed67777438030.png",
        ),
        (
            "虾米音乐",
            "https://img.kookapp.cn/mf-assets/v1/profile_new/static/media/xiamipc.012ed67777438030.png",
        ),
        ("foobar2000", ""),
        ("", ""),
    ];
    for (software, expected) in cases {
        let detail = json!({
            "id": "u-music",
            "username": "听歌",
            "online": true,
            "music": {
                "software": software,
                "music_name": "曲目",
                "singer": "歌手",
                "start_time": 1_795_833_463_i64
            }
        });
        let p = build_kook_profile("u-music", None, &detail, None, None).unwrap();
        let act = p.activity.unwrap();
        assert_eq!(act.kind, ActivityKind::Music);
        assert_eq!(act.icon, expected, "software={software}");
    }
}
