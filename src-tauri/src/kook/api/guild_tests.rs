use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;

use super::guild::{guild_view_inflight_count, guild_view_inflight_mask};
use super::tests::read_http_request;
use super::*;

type RawReq = (String, String, Vec<(String, String)>, Vec<u8>);

fn sample_guild_view(guild_id: &str, channel_id: &str, owner_id: &str) -> String {
    json!({
        "code": 0,
        "message": "ok",
        "data": {
            "id": guild_id,
            "user_id": owner_id,
            "is_master": false,
            "my_roles": [1],
            "roles": [
                { "role_id": 0, "name": "@全体成员", "color": 0, "position": 999, "hoist": 0, "permissions": 2048 },
                { "role_id": 1, "name": "成员", "color": 0, "position": 1, "hoist": 0, "permissions": 4096 }
            ],
            "channels": [
                { "id": channel_id, "name": "综合", "type": 1, "parent_id": "", "level": 0, "limit_amount": 0 }
            ]
        }
    })
    .to_string()
}

fn header_of(headers: &[(String, String)], key: &str) -> Option<String> {
    headers
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
}

fn test_api(base: &str, token: Option<&str>) -> Api {
    Api::with_base_url_for_test(base.to_owned(), token.map(str::to_owned)).unwrap()
}

async fn accept_req(listener: &TcpListener) -> (TcpStream, RawReq) {
    let (mut sock, _) = listener.accept().await.unwrap();
    let req = read_http_request(&mut sock).await;
    (sock, req)
}

async fn write_json(sock: &mut TcpStream, body: &str) {
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = sock.write_all(resp.as_bytes()).await;
}

async fn wait_mask(base: &str, token: Option<&str>, guild_id: &str, want: u8) {
    tokio::time::timeout(Duration::from_secs(2), async {
        while guild_view_inflight_mask(base, token, guild_id) != want {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn guild_view_coalesces_complementary_concurrent_and_refetches_sequential() {
    let _g = crate::audio::denoise::TEST_LOCK.lock().await;
    clear_guild_view_pool();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let captured = Arc::new(Mutex::new(Vec::new()));
    let sink = captured.clone();
    let r1_arrived = Arc::new(Notify::new());
    let allow_r1 = Arc::new(Notify::new());
    let (r1_a, r1_go) = (r1_arrived.clone(), allow_r1.clone());

    let server = tokio::spawn(async move {
        let (mut s1, req1) = accept_req(&listener).await;
        sink.lock().unwrap().push(req1);
        r1_a.notify_one();
        r1_go.notified().await;
        write_json(&mut s1, &sample_guild_view("g-1", "c-1", "owner-1")).await;

        for (cid, owner) in [("c-2", "owner-2"), ("c-3", "owner-3")] {
            let (mut s, req) = accept_req(&listener).await;
            sink.lock().unwrap().push(req);
            write_json(&mut s, &sample_guild_view("g-1", cid, owner)).await;
        }
    });

    let api_a = test_api(&base, Some("tok-1"));
    let api_b = test_api(&base, Some("tok-1"));
    let f1 = tokio::spawn({
        let a = api_a.clone();
        async move { a.channels("g-1").await }
    });
    r1_arrived.notified().await;

    let f2 = tokio::spawn({
        let b = api_b.clone();
        async move { b.guild_access("g-1").await }
    });
    wait_mask(&base, Some("tok-1"), "g-1", 3).await;
    allow_r1.notify_one();

    let channels = f1.await.unwrap().unwrap();
    let access = f2.await.unwrap().unwrap();
    assert_eq!(channels[0].id, "c-1");
    assert_eq!(access.guild_id, "g-1");
    assert_eq!(access.owner_id, "owner-1");
    assert_eq!(captured.lock().unwrap().len(), 1);
    assert_eq!(guild_view_inflight_count(), 0);

    assert_eq!(api_a.channels("g-1").await.unwrap()[0].id, "c-2");
    assert_eq!(api_b.guild_access("g-1").await.unwrap().owner_id, "owner-3");
    server.await.unwrap();

    let reqs = captured.lock().unwrap();
    assert_eq!(reqs.len(), 3);
    assert_eq!(reqs[0].0, "GET");
    assert_eq!(reqs[0].1, "/api/v2/guild/view?id=g-1");
    assert_eq!(
        header_of(&reqs[0].2, "authorization").as_deref(),
        Some("tok-1")
    );
}

#[tokio::test]
async fn guild_view_same_caller_does_not_reuse_and_old_completion_preserves_new_slot() {
    let _g = crate::audio::denoise::TEST_LOCK.lock().await;
    clear_guild_view_pool();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let hits = Arc::new(Mutex::new(0usize));
    let hits_srv = hits.clone();
    let (a1_arrived, a1_release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (a2_arrived, a2_release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (c1_arrived, c2_arrived, c2_release) = (
        Arc::new(Notify::new()),
        Arc::new(Notify::new()),
        Arc::new(Notify::new()),
    );
    let (a1_a, a1_r) = (a1_arrived.clone(), a1_release.clone());
    let (a2_a, a2_r) = (a2_arrived.clone(), a2_release.clone());
    let (c1_a, c2_a, c2_r) = (c1_arrived.clone(), c2_arrived.clone(), c2_release.clone());

    let server = tokio::spawn(async move {
        let (mut s1, _) = accept_req(&listener).await;
        *hits_srv.lock().unwrap() += 1;
        a1_a.notify_one();
        let h1 = tokio::spawn(async move {
            a1_r.notified().await;
            write_json(&mut s1, &sample_guild_view("g-acc", "c-old", "owner-old")).await;
        });
        let (mut s2, _) = accept_req(&listener).await;
        *hits_srv.lock().unwrap() += 1;
        a2_a.notify_one();
        let h2 = tokio::spawn(async move {
            a2_r.notified().await;
            write_json(&mut s2, &sample_guild_view("g-acc", "c-new", "owner-new")).await;
        });
        h1.await.unwrap();
        h2.await.unwrap();

        let (s3, _) = accept_req(&listener).await;
        *hits_srv.lock().unwrap() += 1;
        c1_a.notify_one();
        let (mut s4, _) = accept_req(&listener).await;
        *hits_srv.lock().unwrap() += 1;
        c2_a.notify_one();
        c2_r.notified().await;
        let fresh = sample_guild_view("g-ch", "c-fresh", "owner-fresh");
        write_json(&mut s4, &fresh).await;
        drop(s3);
    });

    let api = test_api(&base, Some("tok-same"));
    let acc_first = tokio::spawn({
        let api = api.clone();
        async move { api.guild_access("g-acc").await }
    });
    a1_arrived.notified().await;
    let acc_second = tokio::spawn({
        let api = api.clone();
        async move { api.guild_access("g-acc").await }
    });
    a2_arrived.notified().await;

    a1_release.notify_one();
    assert_eq!(acc_first.await.unwrap().unwrap().owner_id, "owner-old");
    let ch_join = tokio::spawn({
        let api = api.clone();
        async move { api.channels("g-acc").await }
    });
    wait_mask(&base, Some("tok-same"), "g-acc", 3).await;
    a2_release.notify_one();
    assert_eq!(acc_second.await.unwrap().unwrap().owner_id, "owner-new");
    assert_eq!(ch_join.await.unwrap().unwrap()[0].id, "c-new");
    assert_eq!(*hits.lock().unwrap(), 2);

    let ch_first = tokio::spawn({
        let api = api.clone();
        async move { api.channels("g-ch").await }
    });
    c1_arrived.notified().await;
    let ch_second = tokio::spawn({
        let api = api.clone();
        async move { api.channels("g-ch").await }
    });
    c2_arrived.notified().await;
    ch_first.abort();
    assert!(ch_first.await.is_err());

    let acc_join = tokio::spawn({
        let api = api.clone();
        async move { api.guild_access("g-ch").await }
    });
    wait_mask(&base, Some("tok-same"), "g-ch", 3).await;
    c2_release.notify_one();
    assert_eq!(ch_second.await.unwrap().unwrap()[0].id, "c-fresh");
    assert_eq!(acc_join.await.unwrap().unwrap().owner_id, "owner-fresh");
    server.await.unwrap();
    assert_eq!(*hits.lock().unwrap(), 4);
    assert_eq!(guild_view_inflight_count(), 0);
}

#[tokio::test]
async fn guild_view_lead_error_and_cancel_unblock_waiter_to_fallback() {
    let _g = crate::audio::denoise::TEST_LOCK.lock().await;
    clear_guild_view_pool();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (e1_arrived, e1_release, d1_arrived) = (
        Arc::new(Notify::new()),
        Arc::new(Notify::new()),
        Arc::new(Notify::new()),
    );
    let (e1_a, e1_r, d1_a) = (e1_arrived.clone(), e1_release.clone(), d1_arrived.clone());

    let server = tokio::spawn(async move {
        let (mut s1, _) = accept_req(&listener).await;
        e1_a.notify_one();
        e1_r.notified().await;
        write_json(&mut s1, r#"{"code":40000,"message":"临时失败","data":{}}"#).await;

        let (mut s2, _) = accept_req(&listener).await;
        write_json(&mut s2, &sample_guild_view("g-err", "c-ok", "owner-ok")).await;

        let (s3, _) = accept_req(&listener).await;
        d1_a.notify_one();
        let (mut s4, _) = accept_req(&listener).await;
        let body = sample_guild_view("g-drop", "c-drop", "owner-after-drop");
        write_json(&mut s4, &body).await;
        drop(s3);
    });

    let api_a = test_api(&base, Some("tok-err"));
    let api_b = test_api(&base, Some("tok-err"));

    let lead_err = tokio::spawn({
        let api = api_a.clone();
        async move { api.channels("g-err").await }
    });
    e1_arrived.notified().await;
    let wait_err = tokio::spawn({
        let api = api_b.clone();
        async move { api.guild_access("g-err").await }
    });
    wait_mask(&base, Some("tok-err"), "g-err", 3).await;
    e1_release.notify_one();
    assert!(lead_err.await.unwrap().is_err());
    assert_eq!(wait_err.await.unwrap().unwrap().owner_id, "owner-ok");

    let lead_drop = tokio::spawn({
        let api = api_a.clone();
        async move { api.channels("g-drop").await }
    });
    d1_arrived.notified().await;
    let wait_drop = tokio::spawn({
        let api = api_b.clone();
        async move { api.guild_access("g-drop").await }
    });
    wait_mask(&base, Some("tok-err"), "g-drop", 3).await;
    lead_drop.abort();
    assert!(lead_drop.await.is_err());
    assert_eq!(
        wait_drop.await.unwrap().unwrap().owner_id,
        "owner-after-drop"
    );
    server.await.unwrap();
    assert_eq!(guild_view_inflight_count(), 0);
}

#[tokio::test]
async fn guild_view_isolates_tokens_guilds_and_never_skips_activate() {
    let _g = crate::audio::denoise::TEST_LOCK.lock().await;
    clear_guild_view_pool();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let captured = Arc::new(Mutex::new(Vec::new()));
    let sink = captured.clone();
    let (held_arrived, held_release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (h_a, h_r) = (held_arrived.clone(), held_release.clone());

    let server = tokio::spawn(async move {
        let mut tasks = Vec::new();
        for idx in 0..5 {
            let (mut sock, req) = accept_req(&listener).await;
            let (sink, h_a, h_r) = (sink.clone(), h_a.clone(), h_r.clone());
            tasks.push(tokio::spawn(async move {
                let auth = header_of(&req.2, "authorization").unwrap_or_default();
                let path = req.1.clone();
                sink.lock().unwrap().push(req);
                if idx == 0 {
                    h_a.notify_one();
                    h_r.notified().await;
                }
                let gid = if path.contains("id=g-2") {
                    "g-2"
                } else {
                    "g-1"
                };
                let owner = match auth.as_str() {
                    "tok-b" => "owner-b",
                    "" => "owner-none",
                    _ => "owner-a",
                };
                let body = sample_guild_view(gid, &format!("{gid}-{owner}"), owner);
                write_json(&mut sock, &body).await;
            }));
        }
        for t in tasks {
            t.await.unwrap();
        }
    });

    let api_a = test_api(&base, Some("tok-a"));
    let api_b = test_api(&base, Some("tok-b"));
    let api_none = test_api(&base, None);
    let held = tokio::spawn({
        let api = api_a.clone();
        async move { api.channels("g-1").await }
    });
    held_arrived.notified().await;

    assert_eq!(api_b.guild_access("g-1").await.unwrap().owner_id, "owner-b");
    assert_eq!(api_a.guild_access("g-2").await.unwrap().guild_id, "g-2");
    assert_eq!(
        api_none.guild_access("g-1").await.unwrap().owner_id,
        "owner-none"
    );
    assert_eq!(
        api_a.activate_guild("g-1", "sess-7").await.unwrap()["id"],
        "g-1"
    );

    held_release.notify_one();
    assert_eq!(held.await.unwrap().unwrap()[0].id, "g-1-owner-a");
    server.await.unwrap();

    let reqs = captured.lock().unwrap();
    assert_eq!(reqs.len(), 5);
    let act = reqs
        .iter()
        .find(|r| r.1 == "/api/v2/guild/view?id=g-1&active_id=g-1")
        .unwrap();
    assert_eq!(
        header_of(&act.2, "x-client-sessionid").as_deref(),
        Some("sess-7")
    );
    assert_eq!(guild_view_inflight_count(), 0);
}

#[tokio::test]
async fn guild_view_clear_and_account_reset_empty_inflight_without_waking_old_waiters() {
    let _g = crate::audio::denoise::TEST_LOCK.lock().await;
    clear_guild_view_pool();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let hits = Arc::new(Mutex::new(0usize));
    let hits_srv = hits.clone();
    let (r1_arrived, r1_release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (r3_arrived, r3_release) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
    let (r1_a, r1_r) = (r1_arrived.clone(), r1_release.clone());
    let (r3_a, r3_r) = (r3_arrived.clone(), r3_release.clone());

    let server = tokio::spawn(async move {
        let (mut s1, _) = accept_req(&listener).await;
        *hits_srv.lock().unwrap() += 1;
        r1_a.notify_one();
        let h1 = tokio::spawn(async move {
            r1_r.notified().await;
            let body = sample_guild_view("g-clr", "c-before", "owner-before");
            write_json(&mut s1, &body).await;
        });

        let (mut s2, _) = accept_req(&listener).await;
        *hits_srv.lock().unwrap() += 1;
        let body = sample_guild_view("g-clr", "c-after", "owner-after");
        write_json(&mut s2, &body).await;
        h1.await.unwrap();

        let (mut s3, _) = accept_req(&listener).await;
        *hits_srv.lock().unwrap() += 1;
        r3_a.notify_one();
        r3_r.notified().await;
        let body = sample_guild_view("g-rst", "c-reset", "owner-reset");
        write_json(&mut s3, &body).await;
    });

    let api = test_api(&base, Some("tok-clr"));
    let lead = tokio::spawn({
        let api = api.clone();
        async move { api.channels("g-clr").await }
    });
    r1_arrived.notified().await;
    let waiter = tokio::spawn({
        let api = api.clone();
        async move { api.guild_access("g-clr").await }
    });
    wait_mask(&base, Some("tok-clr"), "g-clr", 3).await;
    assert_eq!(guild_view_inflight_count(), 1);

    clear_guild_view_pool();
    assert_eq!(guild_view_inflight_count(), 0);
    assert_eq!(
        api.guild_access("g-clr").await.unwrap().owner_id,
        "owner-after"
    );
    assert_eq!(*hits.lock().unwrap(), 2);

    r1_release.notify_one();
    assert_eq!(lead.await.unwrap().unwrap()[0].id, "c-before");
    assert_eq!(waiter.await.unwrap().unwrap().owner_id, "owner-before");
    assert_eq!(*hits.lock().unwrap(), 2);

    let reset_lead = tokio::spawn({
        let api = api.clone();
        async move { api.channels("g-rst").await }
    });
    r3_arrived.notified().await;
    assert_eq!(guild_view_inflight_count(), 1);

    let mut state = crate::commands::AppState {
        token: Some("tok-clr".into()),
        ..crate::commands::AppState::default()
    };
    crate::commands::reset(&mut state);
    assert_eq!(guild_view_inflight_count(), 0);

    r3_release.notify_one();
    assert_eq!(reset_lead.await.unwrap().unwrap()[0].id, "c-reset");
    server.await.unwrap();
    assert_eq!(*hits.lock().unwrap(), 3);
}
