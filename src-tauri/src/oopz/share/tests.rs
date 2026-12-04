use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use base64::Engine;
use flate2::Compression;
use flate2::write::ZlibEncoder;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;
use crate::platform::types::{Channel, ChannelKind, LiveInfo, VoiceUser};

fn sample_channel(id: &str, users: Vec<VoiceUser>) -> Channel {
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

fn live_user(id: &str, limit: Option<u32>) -> VoiceUser {
    VoiceUser {
        id: id.into(),
        username: id.into(),
        nickname: id.into(),
        identify_num: String::new(),
        avatar: String::new(),
        live: limit.map(|audience_limit| LiveInfo {
            resolution: 720,
            frame_rate: 30,
            start_time: 0,
            audience_count: 0,
            audience_limit,
        }),
        pid: String::new(),
        common_id: String::new(),
    }
}

fn fake_rtc_token(app_id: &str, room: &str, uid: &str) -> String {
    let mut raw = Vec::new();
    raw.extend_from_slice(&0u16.to_le_bytes());
    raw.extend_from_slice(&(u16::try_from(app_id.len()).unwrap()).to_le_bytes());
    raw.extend_from_slice(app_id.as_bytes());
    raw.extend_from_slice(&1u32.to_le_bytes());
    raw.extend_from_slice(&3600u32.to_le_bytes());
    raw.extend_from_slice(&42u32.to_le_bytes());
    raw.extend_from_slice(&1u16.to_le_bytes());
    raw.extend_from_slice(&1u16.to_le_bytes());
    raw.extend_from_slice(&0u16.to_le_bytes());
    raw.extend_from_slice(&(u16::try_from(room.len()).unwrap()).to_le_bytes());
    raw.extend_from_slice(room.as_bytes());
    raw.extend_from_slice(&(u16::try_from(uid.len()).unwrap()).to_le_bytes());
    raw.extend_from_slice(uid.as_bytes());
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(&raw).unwrap();
    let compressed = enc.finish().unwrap();
    format!(
        "007{}",
        base64::engine::general_purpose::STANDARD.encode(compressed)
    )
}

async fn write_http_json(sock: &mut tokio::net::TcpStream, status: &str, body: &Value) {
    let text = serde_json::to_string(body).unwrap();
    let resp = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        text.len(),
        text
    );
    sock.write_all(resp.as_bytes()).await.unwrap();
}

async fn read_http_req(sock: &mut tokio::net::TcpStream) -> String {
    let mut buf = [0u8; 4096];
    let n = sock.read(&mut buf).await.unwrap();
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

#[test]
fn cache_tracks_and_preserves_live_audience_limit() {
    let cache = OopzCache::default();
    let ch = sample_channel(
        "ch-1",
        vec![VoiceUser {
            id: "u-1".into(),
            username: "甲".into(),
            nickname: "甲昵称".into(),
            identify_num: String::new(),
            avatar: "https://a.test/1.png".into(),
            live: Some(LiveInfo {
                resolution: 720,
                frame_rate: 30,
                start_time: 0,
                audience_count: 0,
                audience_limit: 25,
            }),
            pid: "1001".into(),
            common_id: "1001".into(),
        }],
    );
    cache.record_channels("area-1", &[ch], true);
    assert_eq!(cache.live_audience_limit("ch-1", "u-1"), 25);

    cache.record_channels("area-1", &[sample_channel("ch-1", Vec::new())], false);
    assert_eq!(cache.live_audience_limit("ch-1", "u-1"), 25);

    cache.record_channels("area-1", &[sample_channel("ch-1", Vec::new())], true);
    assert_eq!(cache.live_audience_limit("ch-1", "u-1"), 0);

    cache.set_live_audience_limit("ch-1", "u-1", 25);
    cache.record_channels(
        "area-1",
        &[sample_channel("ch-1", vec![live_user("u-1", Some(0))])],
        true,
    );
    assert_eq!(cache.live_audience_limit("ch-1", "u-1"), 25);

    cache.record_channels(
        "area-1",
        &[sample_channel(
            "ch-1",
            vec![live_user("u-1", Some(3)), live_user("u-2", None)],
        )],
        true,
    );
    assert_eq!(cache.live_audience_limit("ch-1", "u-1"), 3);

    cache.record_channels(
        "area-1",
        &[sample_channel("ch-1", vec![live_user("u-1", None)])],
        true,
    );
    assert_eq!(cache.live_audience_limit("ch-1", "u-1"), 0);

    cache.set_live_audience_limit("ch-1", "u-1", 40);
    assert_eq!(cache.live_audience_limit("ch-1", "u-1"), 40);
    cache.set_voice_member("area-1", "ch-1", "u-1", false);
    assert_eq!(cache.live_audience_limit("ch-1", "u-1"), 0);
    cache.set_live_audience_limit("ch-1", "u-2", 15);
    cache.remove_channel("ch-1");
    assert_eq!(cache.live_audience_limit("ch-1", "u-2"), 0);
}

#[test]
fn parses_people_limit_from_number_and_string() {
    assert_eq!(parse_people_limit(&json!({ "peopleLimit": 30 })), Some(30));
    assert_eq!(
        parse_people_limit(&json!({ "peopleLimit": "18" })),
        Some(18)
    );
    assert_eq!(parse_people_limit(&json!({ "peopleLimit": 0 })), None);
    assert_eq!(parse_people_limit(&json!({})), None);
}

#[test]
fn extract_member_people_limit_validates_screen_sharing_state() {
    let data = json!({
        "channelMembers": {
            "ch-1": [
                { "uid": "u-open", "screenSharingState": "OPEN", "peopleLimit": 5 },
                { "uid": "u-open-lower", "screenSharingState": "open", "peopleLimit": "7" },
                { "uid": "u-absent", "peopleLimit": 9 },
                { "uid": "u-empty", "screenSharingState": " ", "peopleLimit": 11 },
                { "uid": "u-close", "screenSharingState": "CLOSE", "peopleLimit": 13 },
                { "uid": "u-other", "screenSharingState": "NONE", "peopleLimit": 15 }
            ]
        }
    });
    assert_eq!(
        extract_member_people_limit(&data, "ch-1", "u-open"),
        Some(5)
    );
    assert_eq!(
        extract_member_people_limit(&data, "ch-1", "u-open-lower"),
        Some(7)
    );
    assert_eq!(extract_member_people_limit(&data, "ch-1", "u-absent"), None);
    assert_eq!(extract_member_people_limit(&data, "ch-1", "u-empty"), None);
    assert_eq!(extract_member_people_limit(&data, "ch-1", "u-close"), None);
    assert_eq!(extract_member_people_limit(&data, "ch-1", "u-other"), None);
}

async fn spawn_person_infos_mock() -> (
    std::net::SocketAddr,
    Arc<AtomicUsize>,
    tokio::task::JoinHandle<()>,
) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let hits = Arc::new(AtomicUsize::new(0));
    let hits_srv = hits.clone();
    let server = tokio::spawn(async move {
        for round in 0..2 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let req = read_http_req(&mut sock).await;
            hits_srv.fetch_add(1, Ordering::SeqCst);
            assert!(req.contains("/client/v1/person/v1/personInfos"), "{req}");
            if round == 0 {
                assert!(req.contains("2002") && req.contains("9999") && !req.contains("1001"));
                let data = json!([{
                    "uid": "uid-2", "pid": "2002", "userCommonId": "2002",
                    "name": "远端用户", "avatar": "https://img.test/2.png"
                }]);
                write_http_json(
                    &mut sock,
                    "200 OK",
                    &json!({ "status": true, "code": "200", "data": data }),
                )
                .await;
            } else {
                assert!(req.contains("9999") && !req.contains("2002"));
                let data = json!([{
                    "uid": "uid-9", "pid": "9999", "userCommonId": "9999",
                    "name": "补齐用户", "avatar": "https://img.test/9.png"
                }]);
                write_http_json(
                    &mut sock,
                    "200 OK",
                    &json!({ "status": true, "code": "200", "data": data }),
                )
                .await;
            }
        }
    });
    (addr, hits, server)
}

#[tokio::test]
async fn resolve_viewers_uses_cache_negative_ttl_and_cached_snapshot() {
    let (addr, hits, server) = spawn_person_infos_mock().await;
    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        "dev-1".into(),
        Some(("uid-self".into(), "sig-1".into())),
    )
    .unwrap();
    let cache = OopzCache::default();
    cache.remember_person(CachedPerson {
        uid: "uid-1".into(),
        pid: "1001".into(),
        common_id: "1001".into(),
        name: "缓存用户".into(),
        avatar: "https://img.test/1.png".into(),
        bot: false,
        system: false,
    });
    cache.set_live_audience_limit("ch-1", "uid-self", 12);

    let sig = OopzShareSignaling::new(api, cache.clone(), "area-1".into(), "777".into());
    assert_eq!(sig.viewer_protocol(), ViewerProtocol::OopzDataStream);
    assert_eq!(sig.audience_limit("ch-1", "uid-self"), 12);

    let ids = vec![
        "1001".into(),
        "2002".into(),
        "1001".into(),
        "9999".into(),
        String::new(),
    ];
    let (snap, needs) = sig.cached_viewers(&ids);
    assert!(needs);
    assert_eq!(snap.len(), 3);
    assert_eq!(snap[0].id, "uid-1");
    assert_eq!(snap[1].id, "2002");
    assert_eq!(snap[2].id, "9999");

    let got = sig.resolve_viewers(&ids).await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);
    assert_eq!(got[0].id, "uid-1");
    assert_eq!(got[1].id, "uid-2");
    assert_eq!(got[1].name.as_deref(), Some("远端用户"));
    assert_eq!(got[2].id, "9999");
    assert_eq!(cache.uid_for_common("2002").as_deref(), Some("uid-2"));

    assert!(!sig.cached_viewers(&ids).1);
    let _ = sig.resolve_viewers(&ids).await;
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    let expired = Instant::now()
        .checked_sub(Duration::from_secs(1))
        .unwrap_or_else(Instant::now);
    sig.missing_pids
        .lock()
        .unwrap()
        .insert("9999".into(), expired);
    assert!(sig.cached_viewers(&ids).1);
    let refreshed = sig.resolve_viewers(&ids).await;
    server.await.unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 2);
    assert_eq!(refreshed[2].id, "uid-9");
    assert_eq!(refreshed[2].name.as_deref(), Some("补齐用户"));
    assert!(!sig.missing_pids.lock().unwrap().contains_key("9999"));
}

async fn wait_for_limit(sig: &OopzShareSignaling, expected: u32) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if sig.audience_limit("ch-1", "uid-self") == expected {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(sig.audience_limit("ch-1", "uid-self"), expected);
}

async fn spawn_live_limit_mock(
    token: String,
    first_members_gate: Arc<tokio::sync::Notify>,
) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let members_calls = Arc::new(AtomicUsize::new(0));
        let mut tasks = Vec::new();
        for _ in 0..9 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let token = token.clone();
            let calls = Arc::clone(&members_calls);
            let gate = Arc::clone(&first_members_gate);
            tasks.push(tokio::spawn(async move {
                let req = read_http_req(&mut sock).await;
                if req.contains("/screenSharing/v2/sign") {
                    write_http_json(
                        &mut sock,
                        "200 OK",
                        &json!({ "status": true, "code": "200", "data": { "signPid": token, "roomId": "room-1" } }),
                    )
                    .await;
                } else if req.contains("/screenSharing/v1/stateSave") {
                    write_http_json(
                        &mut sock,
                        "200 OK",
                        &json!({ "status": true, "code": "200", "data": true }),
                    )
                    .await;
                } else if req.contains("/area/v3/channel/membersByChannels") {
                    let n = calls.fetch_add(1, Ordering::SeqCst) + 1;
                    if n == 1 {
                        gate.notified().await;
                    }
                    let (status, body) = match n {
                        1 => (
                            "200 OK",
                            json!({ "status": true, "code": "200", "data": { "channelMembers": { "ch-1": [{ "uid": "other", "screenSharingState": "OPEN", "peopleLimit": 50 }, { "uid": "uid-self", "screenSharingState": "OPEN", "peopleLimit": 3 }] } } }),
                        ),
                        2 => (
                            "200 OK",
                            json!({ "status": true, "code": "200", "data": { "channelMembers": { "ch-1": [{ "uid": "uid-self", "screenSharingState": "OPEN", "peopleLimit": 8 }] } } }),
                        ),
                        _ => (
                            "500 Internal Server Error",
                            json!({ "status": false, "code": "500" }),
                        ),
                    };
                    write_http_json(&mut sock, status, &body).await;
                } else {
                    panic!("unexpected request: {req}");
                }
            }));
        }
        for t in tasks {
            t.await.unwrap();
        }
    });
    (addr, server)
}

#[tokio::test]
async fn start_live_and_update_live_refresh_people_limit_in_background() {
    let token = fake_rtc_token("test-app-id", "room-1", "777");
    let first_gate = Arc::new(tokio::sync::Notify::new());
    let (addr, server) = spawn_live_limit_mock(token.clone(), Arc::clone(&first_gate)).await;
    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        "dev-1".into(),
        Some(("uid-self".into(), "sig-1".into())),
    )
    .unwrap();
    let sig = OopzShareSignaling::new(api, OopzCache::default(), "area-1".into(), "777".into());

    let tier_360 = Tier {
        resolution: 360,
        frame_rate: 15,
        mode: 0,
    };
    let grant = sig
        .start_live("ch-1", "uid-self", tier_360, Vendor::Agora)
        .await
        .unwrap();
    assert_eq!(grant.credentials.token, token);
    assert_eq!(sig.audience_limit("ch-1", "uid-self"), 0);
    first_gate.notify_one();
    wait_for_limit(&sig, 3).await;

    let tier_720 = Tier {
        resolution: 720,
        frame_rate: 30,
        mode: 0,
    };
    assert_eq!(
        sig.update_live("ch-1", "uid-self", tier_720).await.unwrap(),
        2_000_000
    );
    wait_for_limit(&sig, 8).await;

    let tier_1080 = Tier {
        resolution: 1080,
        frame_rate: 30,
        mode: 0,
    };
    assert_eq!(
        sig.update_live("ch-1", "uid-self", tier_1080)
            .await
            .unwrap(),
        4_000_000
    );
    server.await.unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(sig.audience_limit("ch-1", "uid-self"), 8);
}

async fn run_inflight_limit_race<F, Fut>(expected_reqs: usize, race: F) -> u32
where
    F: FnOnce(OopzShareSignaling, OopzCache) -> Fut,
    Fut: std::future::Future<Output = OopzShareSignaling>,
{
    let token = fake_rtc_token("test-app-id", "room-1", "777");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let members_seen = Arc::new(tokio::sync::Notify::new());
    let release_members = Arc::new(tokio::sync::Notify::new());
    let seen_srv = Arc::clone(&members_seen);
    let release_srv = Arc::clone(&release_members);
    let tok_srv = token.clone();
    let server = tokio::spawn(async move {
        let mut tasks = Vec::new();
        for _ in 0..expected_reqs {
            let (mut sock, _) = listener.accept().await.unwrap();
            let seen = Arc::clone(&seen_srv);
            let release = Arc::clone(&release_srv);
            let tok = tok_srv.clone();
            tasks.push(tokio::spawn(async move {
                let req = read_http_req(&mut sock).await;
                if req.contains("/screenSharing/v2/sign") {
                    write_http_json(
                        &mut sock,
                        "200 OK",
                        &json!({ "status": true, "code": "200", "data": { "signPid": tok, "roomId": "room-1" } }),
                    )
                    .await;
                } else if req.contains("/screenSharing/v1/stateSave") {
                    write_http_json(
                        &mut sock,
                        "200 OK",
                        &json!({ "status": true, "code": "200", "data": true }),
                    )
                    .await;
                } else if req.contains("/area/v3/channel/membersByChannels") {
                    seen.notify_one();
                    release.notified().await;
                    write_http_json(
                        &mut sock,
                        "200 OK",
                        &json!({ "status": true, "code": "200", "data": { "channelMembers": { "ch-1": [{ "uid": "uid-self", "screenSharingState": "OPEN", "peopleLimit": 12 }] } } }),
                    )
                    .await;
                } else {
                    panic!("unexpected request: {req}");
                }
            }));
        }
        for t in tasks {
            t.await.unwrap();
        }
    });

    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        "dev-1".into(),
        Some(("uid-self".into(), "sig-1".into())),
    )
    .unwrap();
    let cache = OopzCache::default();
    let sig = OopzShareSignaling::new(api, cache.clone(), "area-1".into(), "777".into());
    let tier = Tier {
        resolution: 720,
        frame_rate: 30,
        mode: 0,
    };
    let _ = sig
        .start_live("ch-1", "uid-self", tier, Vendor::Agora)
        .await
        .unwrap();
    members_seen.notified().await;
    let sig = race(sig, cache).await;
    release_members.notify_one();
    server.await.unwrap();
    tokio::time::sleep(Duration::from_millis(30)).await;
    sig.audience_limit("ch-1", "uid-self")
}

#[tokio::test]
async fn stop_live_version_blocks_late_background_limit_response() {
    let limit = run_inflight_limit_race(4, |sig, _| async move {
        sig.stop_live("ch-1", "uid-self").await.unwrap();
        sig
    })
    .await;
    assert_eq!(limit, 0);
}

#[tokio::test]
async fn gateway_event_voice_leave_and_clear_block_late_background_limit_response() {
    let after_event33 = run_inflight_limit_race(3, |sig, cache| async move {
        cache.set_live_audience_limit("ch-1", "uid-self", 25);
        sig
    })
    .await;
    assert_eq!(after_event33, 25);

    let after_leave = run_inflight_limit_race(3, |sig, cache| async move {
        cache.set_voice_member("area-1", "ch-1", "uid-self", false);
        sig
    })
    .await;
    assert_eq!(after_leave, 0);

    let after_clear = run_inflight_limit_race(3, |sig, cache| async move {
        cache.clear();
        sig
    })
    .await;
    assert_eq!(after_clear, 0);
}

#[test]
fn cache_limit_version_is_atomic_across_mutations_and_channels() {
    let cache = OopzCache::default();
    let v1 = cache.bump_live_audience_limit_version("ch-1", "u-1");
    let v2 = cache.bump_live_audience_limit_version("ch-2", "u-2");
    cache.set_voice_member("area-1", "ch-1", "u-other", false);
    assert!(cache.set_live_audience_limit_if_version("ch-1", "u-1", 6, v1));
    assert!(!cache.set_live_audience_limit_if_version("ch-1", "u-1", 9, v1));
    assert_eq!(cache.live_audience_limit("ch-1", "u-1"), 6);

    let v1_next = cache.bump_live_audience_limit_version("ch-1", "u-1");
    cache.remove_channel("ch-1");
    assert!(!cache.set_live_audience_limit_if_version("ch-1", "u-1", 10, v1_next));
    assert!(cache.set_live_audience_limit_if_version("ch-2", "u-2", 8, v2));
    assert_eq!(cache.live_audience_limit("ch-2", "u-2"), 8);

    let v_rec = cache.bump_live_audience_limit_version("ch-2", "u-2");
    cache.record_channels(
        "area-1",
        &[sample_channel("ch-2", vec![live_user("u-2", None)])],
        true,
    );
    assert!(!cache.set_live_audience_limit_if_version("ch-2", "u-2", 14, v_rec));
    assert_eq!(cache.live_audience_limit("ch-2", "u-2"), 0);
}
