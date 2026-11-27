use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::area::validate_public_cdn_url;
use super::{APP_VERSION_NUMBER, OopzApi};
use crate::error::AppError;

async fn read_request(sock: &mut tokio::net::TcpStream) -> (String, String, Option<Value>) {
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

#[tokio::test]
async fn public_cdn_json_rejects_non_https_and_spoofed_domains() {
    let api = OopzApi::with_base_url_for_test(
        "http://127.0.0.1:9".into(),
        "dev-abc".into(),
        Some(("uid-1".into(), "sig-1".into())),
    )
    .unwrap();

    assert!(matches!(
        api.public_cdn_json("not-a-valid-url").await,
        Err(AppError::Format(_))
    ));

    for bad_url in [
        "http://oopz.cn/game.json",
        "http://cdn.oopz.cn/game.json",
        "ftp://cdn.oopz.cn/game.json",
        "file:///etc/passwd",
        "https://evil-oopz.cn/game.json",
        "https://oopz.cn.evil.com/game.json",
        "https://notoopz.cn/game.json",
        "https://cdn.oopz.cn@evil.com/game.json",
        "https://evil.com/oopz.cn/game.json",
    ] {
        let err = api.public_cdn_json(bad_url).await.unwrap_err();
        assert!(
            matches!(err, AppError::Other(ref m) if m == "不支持的配置域名"),
            "{bad_url} -> {err:?}"
        );
    }

    assert!(validate_public_cdn_url("https://oopz.cn/game.json").is_ok());
    assert!(validate_public_cdn_url("https://cdn.oopz.cn/game.json").is_ok());
    assert!(validate_public_cdn_url("https://a.b.oopz.cn/v1/game.json").is_ok());
}

#[tokio::test]
async fn general_settings_and_save_playing_state_wire_format_and_truncation() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let captured = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = captured.clone();
    let server = tokio::spawn(async move {
        for _ in 0..4 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let req = read_request(&mut sock).await;
            sink.lock().unwrap().push(req);
            let ok_body = r#"{"status":true,"code":"200","data":{"ok":true}}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{ok_body}",
                ok_body.len()
            );
            sock.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let api = OopzApi::with_base_url_for_test(
        format!("http://{addr}"),
        "dev-abc".into(),
        Some(("uid-1".into(), "sig-1".into())),
    )
    .unwrap();

    let settings = api.general_settings().await.unwrap();
    assert_eq!(settings["ok"], true);

    api.save_playing_state("英雄联盟", Some(35582), "", "", "GAME")
        .await
        .unwrap();

    let long_song = "一二三四五六七八九十一二三四五六七八九十一二三四五六七八九十超长尾缀";
    assert_eq!(long_song.chars().count(), 34);
    api.save_playing_state("", None, "网易云音乐", long_song, "MUSIC")
        .await
        .unwrap();

    api.save_playing_state("", None, "", "", "GAME")
        .await
        .unwrap();
    server.await.unwrap();

    let reqs = captured.lock().unwrap();
    assert_eq!(reqs.len(), 4);

    assert_eq!(reqs[0].0, "GET");
    assert_eq!(
        reqs[0].1,
        format!("/general/v3/settings?oopzChannel=Web&versionNo={APP_VERSION_NUMBER}")
    );
    assert!(reqs[0].2.is_none());

    assert_eq!(reqs[1].0, "POST");
    assert_eq!(reqs[1].1, "/person/v1/playingState/save");
    assert_eq!(
        reqs[1].2.as_ref().unwrap(),
        &json!({
            "playingState": "英雄联盟",
            "selectorId": null,
            "gameId": 35582,
            "musicState": "",
            "songState": "",
            "display": "GAME",
        })
    );

    assert_eq!(reqs[2].0, "POST");
    assert_eq!(reqs[2].1, "/person/v1/playingState/save");
    let expected_song: String = long_song.chars().take(30).collect();
    assert_eq!(expected_song.chars().count(), 30);
    assert_eq!(
        reqs[2].2.as_ref().unwrap(),
        &json!({
            "playingState": "",
            "selectorId": null,
            "gameId": null,
            "musicState": "网易云音乐",
            "songState": expected_song,
            "display": "MUSIC",
        })
    );

    assert_eq!(reqs[3].0, "POST");
    assert_eq!(reqs[3].1, "/person/v1/playingState/save");
    assert_eq!(
        reqs[3].2.as_ref().unwrap(),
        &json!({
            "playingState": "",
            "selectorId": null,
            "gameId": null,
            "musicState": "",
            "songState": "",
            "display": "GAME",
        })
    );
}
