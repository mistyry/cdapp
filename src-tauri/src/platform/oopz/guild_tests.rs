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
