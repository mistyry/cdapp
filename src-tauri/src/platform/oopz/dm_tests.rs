use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::JoinHandle;

use super::super::{Channel, ChannelKind, VoiceUser};
use super::dm::{fetch_oopz_dm_chats, open_oopz_dm};
use super::parse::{build_person_map, cache_person_map};
use crate::oopz::api::OopzApi;
use crate::oopz::cache::{CachedPerson, OopzCache};

fn cached_person(
    uid: &str,
    pid: &str,
    common_id: &str,
    name: &str,
    avatar: &str,
    bot: bool,
    system: bool,
) -> CachedPerson {
    CachedPerson {
        uid: uid.into(),
        pid: pid.into(),
        common_id: common_id.into(),
        name: name.into(),
        avatar: avatar.into(),
        bot,
        system,
    }
}

fn voice_user(id: &str, pid: &str, common_id: &str, username: &str, avatar: &str) -> VoiceUser {
    VoiceUser {
        id: id.into(),
        username: username.into(),
        nickname: String::new(),
        identify_num: pid.into(),
        avatar: avatar.into(),
        live: None,
        pid: pid.into(),
        common_id: common_id.into(),
    }
}

fn voice_channel(id: &str, users: Vec<VoiceUser>) -> Channel {
    Channel {
        id: id.into(),
        name: "语音".into(),
        kind: ChannelKind::Voice,
        raw_type: 2,
        parent_id: None,
        level: 0,
        limit: 0,
        overwrites: Vec::new(),
        user_overwrites: Vec::new(),
        has_password: false,
        permission_sync: false,
        users,
        preview: String::new(),
        secret: false,
        home: false,
        temp: false,
        raw_kind: String::new(),
        topic: String::new(),
        slow_mode: 0,
        slow_mode_reply: 0,
        voice_quality: String::new(),
        default_layout: 0,
        sort_order: 0,
        is_private: false,
        oopz_access: None,
    }
}

fn ok_body(data: &Value) -> String {
    json!({ "status": true, "code": "200", "data": data }).to_string()
}

async fn read_request_path(sock: &mut tokio::net::TcpStream) -> String {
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
    path
}

async fn spawn_mock_api<F>(dev: &str, count: usize, mut handler: F) -> (OopzApi, JoinHandle<()>)
where
    F: FnMut(&str) -> String + Send + 'static,
{
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for _ in 0..count {
            let (mut sock, _) = listener.accept().await.unwrap();
            let path = read_request_path(&mut sock).await;
            let body = handler(&path);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });
    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        dev.into(),
        Some(("me".into(), "sig".into())),
    )
    .unwrap();
    (api, server)
}

#[test]
fn person_map_parses_service_robot_and_person_flags() {
    let raw = json!([
        { "uid": "u-svc", "pid": "10001", "userCommonId": "10001", "name": "OOPZ 官方服务", "avatar": "https://cdn.oopz.cn/svc.webp", "personType": "SERVICE", "isRobot": false },
        { "uid": "u-robot-type", "pid": "10002", "userCommonId": "10002", "name": "类型机器人", "avatar": "https://cdn.oopz.cn/bot1.webp", "personType": "ROBOT", "isRobot": false },
        { "uid": "u-robot-flag", "pid": "10003", "userCommonId": "10003", "name": "标记机器人", "avatar": "https://cdn.oopz.cn/bot2.webp", "personType": "PERSON", "isRobot": true },
        { "uid": "u-human", "pid": "10004", "userCommonId": "10004", "name": "普通用户", "avatar": "https://cdn.oopz.cn/u.webp", "personType": "PERSON", "isRobot": false }
    ]);
    let map = build_person_map(Some(raw));
    assert!(!map["u-svc"].bot && map["u-svc"].system);
    assert!(map["u-robot-type"].bot && !map["u-robot-type"].system);
    assert!(map["u-robot-flag"].bot && !map["u-robot-flag"].system);
    assert!(!map["u-human"].bot && !map["u-human"].system);

    let cache = OopzCache::default();
    cache_person_map(&cache, &map, &HashMap::new());
    let svc = cache.person("u-svc").unwrap();
    assert!(!svc.bot && svc.system);
    let bot = cache.person("u-robot-flag").unwrap();
    assert!(bot.bot && !bot.system);
}

#[test]
fn cache_merges_bot_and_system_flags_without_clobbering_true() {
    let cache = OopzCache::default();
    cache.remember_person(cached_person(
        "u-svc",
        "10001",
        "10001",
        "OOPZ 官方服务",
        "https://cdn.oopz.cn/svc.webp",
        false,
        true,
    ));
    cache.remember_person(cached_person(
        "u-svc",
        "",
        "",
        "OOPZ 官方服务",
        "",
        false,
        false,
    ));
    let svc = cache.person("u-svc").unwrap();
    assert!(!svc.bot && svc.system);
    assert_eq!(svc.pid, "10001");
    assert_eq!(svc.avatar, "https://cdn.oopz.cn/svc.webp");

    cache.remember_person(cached_person(
        "u-robot-flag",
        "10003",
        "10003",
        "标记机器人",
        "https://cdn.oopz.cn/bot2.webp",
        true,
        false,
    ));
    let vc = voice_channel(
        "vc-1",
        vec![voice_user(
            "u-robot-flag",
            "10003",
            "10003",
            "标记机器人",
            "https://cdn.oopz.cn/bot2.webp",
        )],
    );
    cache.record_channels("area-1", &[vc], true);
    let bot_after_voice = cache.person("u-robot-flag").unwrap();
    assert!(bot_after_voice.bot && !bot_after_voice.system);

    cache.remember_person(cached_person(
        "u-late",
        "20001",
        "20001",
        "延后补齐",
        "",
        false,
        false,
    ));
    cache.remember_person_missing(cached_person(
        "u-late",
        "20001",
        "20001",
        "新名字不应覆盖",
        "https://cdn.oopz.cn/late.webp",
        true,
        false,
    ));
    let late = cache.person("u-late").unwrap();
    assert_eq!(late.name, "延后补齐");
    assert_eq!(late.avatar, "https://cdn.oopz.cn/late.webp");
    assert!(late.bot && !late.system);
}

#[tokio::test]
async fn dm_chats_maps_service_robot_and_person_flags() {
    let (api, server) = spawn_mock_api("dev-dm", 2, |path| {
        if path.starts_with("/im/session/v1/sessions") {
            ok_body(&json!({
                "sessions": [
                    { "sessionId": "s-svc", "uid": "u-svc", "lastTime": 400, "unReadCount": 0 },
                    { "sessionId": "s-bot1", "uid": "u-bot1", "lastTime": 300, "unReadCount": 1 },
                    { "sessionId": "s-bot2", "uid": "u-bot2", "lastTime": 200, "unReadCount": 0 },
                    { "sessionId": "s-user", "uid": "u-user", "lastTime": 100, "unReadCount": 0 }
                ]
            }))
        } else {
            ok_body(&json!([
                { "uid": "u-svc", "pid": "1", "name": "系统通知", "avatar": "", "personType": "SERVICE", "isRobot": false },
                { "uid": "u-bot1", "pid": "2", "name": "机器人甲", "avatar": "", "personType": "ROBOT", "isRobot": false },
                { "uid": "u-bot2", "pid": "3", "name": "机器人乙", "avatar": "", "personType": "PERSON", "isRobot": true },
                { "uid": "u-user", "pid": "4", "name": "普通好友", "avatar": "", "personType": "PERSON", "isRobot": false }
            ]))
        }
    })
    .await;

    let cache = OopzCache::default();
    let page = fetch_oopz_dm_chats(&api, &cache).await.unwrap();
    server.await.unwrap();

    assert_eq!(page.items.len(), 4);
    assert_eq!(page.items[0].target.id, "u-svc");
    assert!(page.items[0].target.system && !page.items[0].target.bot);
    assert_eq!(page.items[1].target.id, "u-bot1");
    assert!(page.items[1].target.bot && !page.items[1].target.system);
    assert_eq!(page.items[2].target.id, "u-bot2");
    assert!(page.items[2].target.bot && !page.items[2].target.system);
    assert_eq!(page.items[3].target.id, "u-user");
    assert!(!page.items[3].target.bot && !page.items[3].target.system);
}

#[tokio::test]
async fn open_dm_preserves_cached_flags_and_accepts_direct_flags() {
    let (api, server) = spawn_mock_api("dev-open", 4, |path| {
        if path.contains("target=u-cached-svc") {
            ok_body(&json!({ "sessionId": "s-1", "uid": "u-cached-svc", "name": "官方服务" }))
        } else if path.contains("target=u-cached-bot") {
            ok_body(&json!({ "sessionId": "s-2", "uid": "u-cached-bot", "name": "助手" }))
        } else if path.contains("target=u-direct-bot") {
            ok_body(
                &json!({ "sessionId": "s-3", "uid": "u-direct-bot", "name": "直连机器人", "isRobot": true }),
            )
        } else {
            ok_body(
                &json!({ "sessionId": "s-4", "uid": "u-direct-human", "name": "普通人", "personType": "PERSON" }),
            )
        }
    })
    .await;

    let cache = OopzCache::default();
    cache.remember_person(cached_person(
        "u-cached-svc",
        "7001",
        "7001",
        "官方服务",
        "https://cdn.oopz.cn/svc.webp",
        false,
        true,
    ));
    cache.remember_person(cached_person(
        "u-cached-bot",
        "7002",
        "7002",
        "助手",
        "",
        true,
        false,
    ));

    let svc = open_oopz_dm(&api, &cache, "u-cached-svc").await.unwrap();
    assert!(svc.target.system && !svc.target.bot);
    assert_eq!(svc.target.identify_num, "7001");
    assert_eq!(svc.target.avatar, "https://cdn.oopz.cn/svc.webp");
    assert!(cache.person("u-cached-svc").unwrap().system);

    let bot = open_oopz_dm(&api, &cache, "u-cached-bot").await.unwrap();
    assert!(bot.target.bot && !bot.target.system);
    assert!(cache.person("u-cached-bot").unwrap().bot);

    let direct_bot = open_oopz_dm(&api, &cache, "u-direct-bot").await.unwrap();
    assert!(direct_bot.target.bot && !direct_bot.target.system);
    assert!(cache.person("u-direct-bot").unwrap().bot);

    let human = open_oopz_dm(&api, &cache, "u-direct-human").await.unwrap();
    assert!(!human.target.bot && !human.target.system);
    server.await.unwrap();
}

#[tokio::test]
async fn open_dm_cold_nameless_flags_do_not_poison_cache_or_block_person_infos() {
    let person_infos_hits = Arc::new(AtomicUsize::new(0));
    let hits = Arc::clone(&person_infos_hits);
    let (api, server) = spawn_mock_api("dev-cold", 4, move |path| {
        if path.contains("target=u-cold-bot-9999") {
            ok_body(
                &json!({ "sessionId": "s-cb", "uid": "u-cold-bot-9999", "pid": "9101", "isRobot": true }),
            )
        } else if path.contains("target=u-cold-svc-8888") {
            ok_body(
                &json!({ "sessionId": "s-cs", "uid": "u-cold-svc-8888", "pid": "9102", "personType": "SERVICE" }),
            )
        } else if path.starts_with("/im/session/v1/sessions") {
            ok_body(&json!({
                "sessions": [
                    { "sessionId": "s-cb", "uid": "u-cold-bot-9999", "lastTime": 200, "unReadCount": 0 },
                    { "sessionId": "s-cs", "uid": "u-cold-svc-8888", "lastTime": 100, "unReadCount": 0 }
                ]
            }))
        } else {
            hits.fetch_add(1, Ordering::SeqCst);
            ok_body(&json!([
                { "uid": "u-cold-bot-9999", "pid": "9101", "name": "冷缓存机器人", "avatar": "https://cdn.oopz.cn/cb.webp", "personType": "PERSON", "isRobot": true },
                { "uid": "u-cold-svc-8888", "pid": "9102", "name": "冷缓存服务号", "avatar": "https://cdn.oopz.cn/cs.webp", "personType": "SERVICE", "isRobot": false }
            ]))
        }
    })
    .await;

    let cache = OopzCache::default();
    let cold_bot = open_oopz_dm(&api, &cache, "u-cold-bot-9999").await.unwrap();
    assert!(cold_bot.target.bot && !cold_bot.target.system);
    assert_eq!(cold_bot.target.username, "u-cold-b");
    assert!(cache.person("u-cold-bot-9999").is_none());
    #[cfg(windows)]
    assert!(cache.uid_for_common("9101").is_none());

    let cold_svc = open_oopz_dm(&api, &cache, "u-cold-svc-8888").await.unwrap();
    assert!(!cold_svc.target.bot && cold_svc.target.system);
    assert_eq!(cold_svc.target.username, "u-cold-s");
    assert!(cache.person("u-cold-svc-8888").is_none());
    #[cfg(windows)]
    assert!(cache.uid_for_common("9102").is_none());

    let page = fetch_oopz_dm_chats(&api, &cache).await.unwrap();
    server.await.unwrap();

    assert_eq!(person_infos_hits.load(Ordering::SeqCst), 1);
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.items[0].target.username, "冷缓存机器人");
    assert_eq!(page.items[0].target.avatar, "https://cdn.oopz.cn/cb.webp");
    assert!(page.items[0].target.bot && !page.items[0].target.system);
    assert_eq!(page.items[1].target.username, "冷缓存服务号");
    assert_eq!(page.items[1].target.avatar, "https://cdn.oopz.cn/cs.webp");
    assert!(!page.items[1].target.bot && page.items[1].target.system);
    let hydrated_bot = cache.person("u-cold-bot-9999").unwrap();
    assert_eq!(hydrated_bot.name, "冷缓存机器人");
    assert!(hydrated_bot.bot && !hydrated_bot.system);
    let hydrated_svc = cache.person("u-cold-svc-8888").unwrap();
    assert_eq!(hydrated_svc.name, "冷缓存服务号");
    assert!(!hydrated_svc.bot && hydrated_svc.system);
}

#[tokio::test]
async fn open_dm_hot_nameless_flags_preserve_name_and_upgrade_cache() {
    let (api, server) = spawn_mock_api("dev-hot", 2, |path| {
        if path.contains("target=u-hot-bot") {
            ok_body(
                &json!({ "sessionId": "s-hb", "uid": "u-hot-bot", "pid": "9991", "isRobot": true }),
            )
        } else {
            ok_body(&json!({ "sessionId": "s-hs", "uid": "u-hot-svc", "personType": "SERVICE" }))
        }
    })
    .await;

    let cache = OopzCache::default();
    cache.remember_person(cached_person(
        "u-hot-bot",
        "8101",
        "CID-8101",
        "热缓存机器人",
        "https://cdn.oopz.cn/hb.webp",
        false,
        false,
    ));
    cache.remember_person(cached_person(
        "u-hot-svc",
        "8102",
        "CID-8102",
        "热缓存服务号",
        "https://cdn.oopz.cn/hs.webp",
        false,
        false,
    ));

    let hot_bot = open_oopz_dm(&api, &cache, "u-hot-bot").await.unwrap();
    assert_eq!(hot_bot.target.username, "热缓存机器人");
    assert!(hot_bot.target.bot && !hot_bot.target.system);
    let cached_bot = cache.person("u-hot-bot").unwrap();
    assert_eq!(cached_bot.name, "热缓存机器人");
    assert_eq!(cached_bot.pid, "8101");
    assert_eq!(cached_bot.common_id, "CID-8101");
    assert!(cached_bot.bot && !cached_bot.system);
    #[cfg(windows)]
    assert!(cache.uid_for_common("9991").is_none());

    let hot_svc = open_oopz_dm(&api, &cache, "u-hot-svc").await.unwrap();
    assert_eq!(hot_svc.target.username, "热缓存服务号");
    assert!(!hot_svc.target.bot && hot_svc.target.system);
    let cached_svc = cache.person("u-hot-svc").unwrap();
    assert_eq!(cached_svc.name, "热缓存服务号");
    assert!(!cached_svc.bot && cached_svc.system);
    server.await.unwrap();
}

#[test]
fn record_channels_preserves_existing_fields_and_indexes_common_and_pid() {
    let cache = OopzCache::default();
    cache.remember_person(cached_person(
        "u-vc-keep",
        "3001",
        "CID-3001",
        "语音原名",
        "https://cdn.oopz.cn/vc.webp",
        true,
        false,
    ));
    let vc = voice_channel(
        "vc-2",
        vec![
            voice_user("u-vc-keep", "", "CID-3001", "", ""),
            voice_user(
                "u-vc-dual",
                "4002",
                "CID-4002",
                "双索引成员",
                "https://cdn.oopz.cn/dual.webp",
            ),
        ],
    );
    cache.record_channels("area-vc", &[vc], true);

    let kept = cache.person("u-vc-keep").unwrap();
    assert_eq!(kept.pid, "3001");
    assert_eq!(kept.common_id, "CID-3001");
    assert_eq!(kept.name, "语音原名");
    assert_eq!(kept.avatar, "https://cdn.oopz.cn/vc.webp");
    assert!(kept.bot && !kept.system);

    let dual = cache.person("u-vc-dual").unwrap();
    assert_eq!(dual.pid, "4002");
    assert_eq!(dual.common_id, "CID-4002");
    assert_eq!(dual.name, "双索引成员");
    #[cfg(windows)]
    {
        assert_eq!(
            cache.uid_for_common("CID-4002").as_deref(),
            Some("u-vc-dual")
        );
        assert_eq!(cache.uid_for_common("4002").as_deref(), Some("u-vc-dual"));
        assert_eq!(
            cache.uid_for_common("CID-3001").as_deref(),
            Some("u-vc-keep")
        );
        assert_eq!(cache.uid_for_common("3001").as_deref(), Some("u-vc-keep"));
    }
}
