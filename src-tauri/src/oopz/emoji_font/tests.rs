use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::io::{AsyncReadExt, AsyncWriteExt};

use super::*;

type TestStrike = (u16, Vec<(usize, [u8; 4], Vec<u8>)>);

fn build_minimal_sbix_ttf(
    num_glyphs: u16,
    groups: &[(u32, u32, u32)],
    strikes: &[TestStrike],
) -> Vec<u8> {
    let mut maxp = Vec::new();
    maxp.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    maxp.extend_from_slice(&num_glyphs.to_be_bytes());

    let mut cmap = Vec::new();
    cmap.extend_from_slice(&0u16.to_be_bytes());
    cmap.extend_from_slice(&1u16.to_be_bytes());
    cmap.extend_from_slice(&3u16.to_be_bytes());
    cmap.extend_from_slice(&10u16.to_be_bytes());
    cmap.extend_from_slice(&12u32.to_be_bytes());
    let sub_len = u32::try_from(16 + groups.len() * 12).unwrap();
    cmap.extend_from_slice(&12u16.to_be_bytes());
    cmap.extend_from_slice(&0u16.to_be_bytes());
    cmap.extend_from_slice(&sub_len.to_be_bytes());
    cmap.extend_from_slice(&0u32.to_be_bytes());
    cmap.extend_from_slice(&u32::try_from(groups.len()).unwrap().to_be_bytes());
    for &(sc, ec, sg) in groups {
        cmap.extend_from_slice(&sc.to_be_bytes());
        cmap.extend_from_slice(&ec.to_be_bytes());
        cmap.extend_from_slice(&sg.to_be_bytes());
    }

    let mut strike_blobs = Vec::new();
    let ng = usize::from(num_glyphs);
    for (ppem, glyphs) in strikes {
        let mut s = Vec::new();
        s.extend_from_slice(&ppem.to_be_bytes());
        s.extend_from_slice(&72u16.to_be_bytes());
        let data_start = 4 + (ng + 1) * 4;
        let mut offsets = vec![0u32; ng + 1];
        let mut payload = Vec::new();
        for (gid, slot) in offsets.iter_mut().enumerate().take(ng) {
            *slot = u32::try_from(data_start + payload.len()).unwrap();
            if let Some((_, tag, bytes)) = glyphs.iter().find(|(g, _, _)| *g == gid) {
                payload.extend_from_slice(&0i16.to_be_bytes());
                payload.extend_from_slice(&0i16.to_be_bytes());
                payload.extend_from_slice(tag);
                payload.extend_from_slice(bytes);
            }
        }
        offsets[ng] = u32::try_from(data_start + payload.len()).unwrap();
        for o in offsets {
            s.extend_from_slice(&o.to_be_bytes());
        }
        s.extend_from_slice(&payload);
        strike_blobs.push(s);
    }

    let mut sbix = Vec::new();
    sbix.extend_from_slice(&1u16.to_be_bytes());
    sbix.extend_from_slice(&1u16.to_be_bytes());
    sbix.extend_from_slice(&u32::try_from(strike_blobs.len()).unwrap().to_be_bytes());
    let mut cursor = 8 + strike_blobs.len() * 4;
    for b in &strike_blobs {
        sbix.extend_from_slice(&u32::try_from(cursor).unwrap().to_be_bytes());
        cursor += b.len();
    }
    for b in strike_blobs {
        sbix.extend_from_slice(&b);
    }

    let tables: [(&[u8; 4], Vec<u8>); 3] = [(b"cmap", cmap), (b"maxp", maxp), (b"sbix", sbix)];
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&u16::try_from(tables.len()).unwrap().to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes());
    let mut off = 12 + tables.len() * 16;
    for (tag, body) in &tables {
        out.extend_from_slice(*tag);
        out.extend_from_slice(&0u32.to_be_bytes());
        out.extend_from_slice(&u32::try_from(off).unwrap().to_be_bytes());
        out.extend_from_slice(&u32::try_from(body.len()).unwrap().to_be_bytes());
        off += body.len();
    }
    for (_, body) in tables {
        out.extend_from_slice(&body);
    }
    out
}

#[test]
fn parses_pua_path_whitelist_and_names() {
    assert_eq!(parse_pua_path("/~oopz/103200.png"), Some(0x0010_3200));
    assert_eq!(parse_pua_path("/~oopz/10320f.png"), Some(0x0010_320F));
    assert_eq!(parse_pua_path("/~oopz/10320A.png"), Some(0x0010_320A));
    assert_eq!(parse_pua_path("/oopz/103200.png"), None);
    assert_eq!(parse_pua_path("/~oopz/1031ff.png"), None);
    assert_eq!(parse_pua_path("/~oopz/103210.png"), None);
    assert_eq!(parse_pua_path("/~oopz/103200"), None);
    assert_eq!(parse_pua_path("/~oopz/../103200.png"), None);
    assert_eq!(parse_pua_path("/100/103200.png"), None);

    assert_eq!(oopz_pua_name(0x0010_3200), Some("无语"));
    assert_eq!(oopz_pua_name(0x0010_3201), Some("皱眉看手机"));
    assert_eq!(oopz_pua_name(0x0010_3208), Some("捂嘴笑"));
    assert_eq!(oopz_pua_name(0x0010_3209), None);
    assert_eq!(oopz_pua_name(0x0010_320A), Some("叹气"));
    assert_eq!(oopz_pua_name(0x0010_320F), Some("狗头"));
    assert!(is_private_use_cp(0xE000));
    assert!(is_private_use_cp(0xF8FF));
    assert!(is_private_use_cp(0x000F_0000));
    assert!(is_private_use_cp(0x0010_3209));
    assert!(is_private_use_cp(0x0010_FFFD));
    assert!(!is_private_use_cp(u32::from('A')));
    assert!(!is_private_use_cp(0x0001_F44D));
}

#[test]
fn extracts_highest_ppem_sbix_pngs_and_rejects_malformed_tables() {
    let png_small = b"\x89PNG\r\n\x1a\nsmall".to_vec();
    let png_large_0 = b"\x89PNG\r\n\x1a\nlarge0".to_vec();
    let png_large_f = b"\x89PNG\r\n\x1a\nlargef".to_vec();
    let ttf = build_minimal_sbix_ttf(
        20,
        &[(0x0010_3200, 0x0010_320F, 2)],
        &[
            (32, vec![(2, *b"png ", png_small)]),
            (
                109,
                vec![
                    (2, *b"png ", png_large_0.clone()),
                    (3, *b"jpg ", b"\x89PNG\r\n\x1a\nbadtag".to_vec()),
                    (4, *b"png ", b"not-a-png-payload".to_vec()),
                    (17, *b"png ", png_large_f.clone()),
                ],
            ),
        ],
    );
    let got = extract_pua_pngs(&ttf);
    assert_eq!(got.len(), 2);
    assert_eq!(got.get(&0x0010_3200), Some(&png_large_0));
    assert_eq!(got.get(&0x0010_320F), Some(&png_large_f));
    assert!(!got.contains_key(&0x0010_3201));
    assert!(!got.contains_key(&0x0010_3202));

    assert!(extract_pua_pngs(b"").is_empty());
    assert!(extract_pua_pngs(b"not a font header at all").is_empty());
    assert!(extract_pua_pngs(&ttf[..20]).is_empty());

    let mut bad_offset = ttf.clone();
    bad_offset[20..24].copy_from_slice(&0xFFFF_FFFFu32.to_be_bytes());
    assert!(extract_pua_pngs(&bad_offset).is_empty());
}

#[test]
fn discovers_web_ver_manifest_url_and_enforces_oopz_host_whitelist() {
    assert_eq!(
        extract_web_ver(r#"<script src="web/00916283ca807tgk9/main.js"></script>"#).as_deref(),
        Some("00916283ca807tgk9")
    );
    assert_eq!(extract_web_ver("<html>no match</html>"), None);
    let manifest = r#"[{"family":"Roboto","fonts":[{"asset":"https://web.oopz.cn/r.ttf"}]},{"family":"app_emoji","fonts":[{"asset":"https://web.oopz.cn/assets/202611/fonts/emoji.ttf"}]}]"#;
    assert_eq!(
        parse_manifest_emoji_url(manifest, "v1234").as_deref(),
        Some("https://web.oopz.cn/assets/202611/fonts/emoji.ttf")
    );
    let rel_manifest = r#"[{"family":"app_emoji","fonts":[{"asset":"fonts/emoji.ttf"}]}]"#;
    assert_eq!(
        parse_manifest_emoji_url(rel_manifest, "v1234").as_deref(),
        Some("https://web.oopz.cn/web/v1234/assets/fonts/emoji.ttf")
    );
    let traversal = r#"[{"family":"app_emoji","fonts":[{"asset":"../secret.ttf"}]}]"#;
    assert_eq!(parse_manifest_emoji_url(traversal, "v1234"), None);

    let evil_manifest = r#"[{"family":"app_emoji","fonts":[{"asset":"https://evil.example/a.ttf"},{"asset":"https://notoopz.cn/a.ttf"},{"asset":"https://oopz.cn.evil.com/a.ttf"},{"asset":"http://web.oopz.cn/a.ttf"}]}]"#;
    assert_eq!(parse_manifest_emoji_url(evil_manifest, "v1234"), None);

    let mixed_manifest = r#"[{"family":"app_emoji","fonts":[{"asset":"https://evil.example/a.ttf"},{"asset":"https://cdn.oopz.cn/emoji.ttf"}]}]"#;
    assert_eq!(
        parse_manifest_emoji_url(mixed_manifest, "v1234").as_deref(),
        Some("https://cdn.oopz.cn/emoji.ttf")
    );

    assert!(is_allowed_oopz_url_str("https://oopz.cn/a.ttf"));
    assert!(is_allowed_oopz_url_str("https://web.oopz.cn/a.ttf"));
    assert!(is_allowed_oopz_url_str("https://a.b.oopz.cn/a.ttf"));
    assert!(!is_allowed_oopz_url_str("http://web.oopz.cn/a.ttf"));
    assert!(!is_allowed_oopz_url_str("https://user@web.oopz.cn/a.ttf"));
    assert!(!is_allowed_oopz_url_str("https://notoopz.cn/a.ttf"));
    assert!(!is_allowed_oopz_url_str("https://oopz.cn.evil.com/a.ttf"));
    assert!(!is_allowed_oopz_url_str("https://.oopz.cn/a.ttf"));
}

#[tokio::test]
async fn negative_cache_cooldown_skips_repeat_download_for_missing_codepoint() {
    let png = b"\x89PNG\r\n\x1a\nhit".to_vec();
    let calls = Arc::new(AtomicUsize::new(0));
    let mut state = FetchState::default();

    let c1 = calls.clone();
    let p1 = png.clone();
    let (res, _) = resolve_with_state(&mut state, 0x0010_3200, move || async move {
        c1.fetch_add(1, Ordering::SeqCst);
        let mut map = HashMap::new();
        map.insert(0x0010_3200, p1);
        Some(map)
    })
    .await;
    assert_eq!(res, Some(png.clone()));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(state.fetched_at.is_some());

    let c2 = calls.clone();
    let (miss, _) = resolve_with_state(&mut state, 0x0010_3209, move || async move {
        c2.fetch_add(1, Ordering::SeqCst);
        Some(HashMap::new())
    })
    .await;
    assert!(miss.is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    let c3 = calls.clone();
    let (hit_again, _) = resolve_with_state(&mut state, 0x0010_3200, move || async move {
        c3.fetch_add(1, Ordering::SeqCst);
        Some(HashMap::new())
    })
    .await;
    assert_eq!(hit_again, Some(png));
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    state.fetched_at = Instant::now().checked_sub(FETCH_COOLDOWN + Duration::from_secs(1));
    let c4 = calls.clone();
    let (retry_miss, _) = resolve_with_state(&mut state, 0x0010_3209, move || async move {
        c4.fetch_add(1, Ordering::SeqCst);
        None
    })
    .await;
    assert!(retry_miss.is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert!(state.failed_at.is_some());

    let c5 = calls.clone();
    let (fail_cool, _) = resolve_with_state(&mut state, 0x0010_3209, move || async move {
        c5.fetch_add(1, Ordering::SeqCst);
        Some(HashMap::new())
    })
    .await;
    assert!(fail_cool.is_none());
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn streaming_read_enforces_bound_and_redirect_policy_blocks_external() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        for _ in 0..3 {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let n = sock.read(&mut buf).await.unwrap();
            let head = String::from_utf8_lossy(&buf[..n]);
            let path = head
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .unwrap_or("");
            match path {
                "/chunked-small" => {
                    let resp = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n4\r\nabcd\r\n4\r\nefgh\r\n0\r\n\r\n";
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
                "/chunked-big" => {
                    let resp = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n10\r\n0123456789abcdef\r\n10\r\n0123456789abcdef\r\n0\r\n\r\n";
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
                "/redir-evil" => {
                    let resp = "HTTP/1.1 302 Found\r\nLocation: https://evil.example/font.ttf\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    let _ = sock.write_all(resp.as_bytes()).await;
                }
                _ => {}
            }
        }
    });

    let plain = reqwest::Client::new();
    let ok_resp = plain
        .get(format!("http://{addr}/chunked-small"))
        .send()
        .await
        .unwrap();
    assert_eq!(
        read_bounded_bytes(ok_resp, 16).await.as_deref(),
        Some(b"abcdefgh".as_slice())
    );

    let big_resp = plain
        .get(format!("http://{addr}/chunked-big"))
        .send()
        .await
        .unwrap();
    assert!(read_bounded_bytes(big_resp, 20).await.is_none());

    let restricted = reqwest::Client::builder()
        .redirect(oopz_redirect_policy())
        .build()
        .unwrap();
    assert!(
        restricted
            .get(format!("http://{addr}/redir-evil"))
            .send()
            .await
            .is_err()
    );
    assert!(
        fetch_font_and_extract(&restricted, &format!("http://{addr}/chunked-small"))
            .await
            .is_none()
    );

    server.await.unwrap();
}
