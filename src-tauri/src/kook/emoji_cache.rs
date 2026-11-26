use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use super::api::Api;

const HOST: &str = "https://img.kookapp.cn/emojis/";

static INFLIGHT: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();

struct KeyLockLease {
    key: String,
    lock: Option<Arc<tokio::sync::Mutex<()>>>,
}

impl KeyLockLease {
    fn acquire(key: &str) -> Self {
        let map = INFLIGHT.get_or_init(|| Mutex::new(HashMap::new()));
        let mut g = map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let lock = g
            .entry(key.to_owned())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone();
        Self {
            key: key.to_owned(),
            lock: Some(lock),
        }
    }

    async fn lock(&self) -> tokio::sync::MutexGuard<'_, ()> {
        let lock = self.lock.as_ref().expect("lease active");
        lock.lock().await
    }
}

impl Drop for KeyLockLease {
    fn drop(&mut self) {
        let Some(lock) = self.lock.take() else {
            return;
        };
        let Some(map) = INFLIGHT.get() else {
            return;
        };
        let mut g = map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let same = g.get(&self.key).is_some_and(|v| Arc::ptr_eq(v, &lock));
        drop(lock);
        if same && g.get(&self.key).is_some_and(|v| Arc::strong_count(v) == 1) {
            g.remove(&self.key);
        }
    }
}

fn id_of(path: &str) -> Option<String> {
    let id = path.trim_start_matches('/').trim_end_matches(".png");
    super::emoji::valid_id(id).then(|| id.to_owned())
}

fn file_of(id: &str) -> Option<PathBuf> {
    crate::storage::cache_file(&format!("emojis/{}.png", id.replace('/', "_")))
}

fn image_content_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.len() >= 6 && (bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a")) {
        Some("image/gif")
    } else if bytes.len() >= 3 && bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

fn valid_image_response(final_url: &str, content_type: &str, bytes: &[u8]) -> bool {
    if final_url.contains("404.raw") || bytes.is_empty() {
        return false;
    }
    let ct = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if ct.starts_with("text/") || ct.contains("html") || ct.contains("json") || ct.contains("xml") {
        return false;
    }
    image_content_type(bytes).is_some()
}

enum CacheRead {
    Valid(Vec<u8>),
    Dirty,
    Miss,
}

async fn read_cache(file: Option<PathBuf>) -> CacheRead {
    let Some(path) = file else {
        return CacheRead::Miss;
    };
    tauri::async_runtime::spawn_blocking(move || match fs::read(&path) {
        Ok(b) if image_content_type(&b).is_some() => CacheRead::Valid(b),
        Ok(_) => CacheRead::Dirty,
        Err(_) => CacheRead::Miss,
    })
    .await
    .unwrap_or(CacheRead::Miss)
}

async fn remove_dirty(file: Option<PathBuf>) {
    let Some(path) = file else {
        return;
    };
    let _ = tauri::async_runtime::spawn_blocking(move || {
        let _ = fs::remove_file(&path);
    })
    .await;
}

async fn fetch_cached_image<W>(
    lock_key: &str,
    url: &str,
    file: Option<PathBuf>,
    write_file: W,
) -> Option<Vec<u8>>
where
    W: FnOnce(&Path, &[u8]) -> std::io::Result<()> + Send + 'static,
{
    if let CacheRead::Valid(b) = read_cache(file.clone()).await {
        return Some(b);
    }
    let lease = KeyLockLease::acquire(lock_key);
    let _guard = lease.lock().await;
    match read_cache(file.clone()).await {
        CacheRead::Valid(b) => Some(b),
        state => {
            let dirty = matches!(state, CacheRead::Dirty);
            let fetched = match Api::new(None).ok() {
                Some(api) => match api.get_image(url).await {
                    Ok(res) => Some(res),
                    Err(e) => {
                        log::debug!("表情下载失败：{e}");
                        None
                    }
                },
                None => None,
            };
            match fetched {
                Some((final_url, content_type, bytes))
                    if valid_image_response(&final_url, &content_type, &bytes) =>
                {
                    let body = bytes.to_vec();
                    if let Some(p) = file {
                        let copy = body.clone();
                        let written =
                            tauri::async_runtime::spawn_blocking(move || write_file(&p, &copy))
                                .await;
                        match written {
                            Ok(Err(e)) => log::debug!("表情缓存写入失败：{e}"),
                            Err(e) => log::debug!("表情缓存任务失败：{e}"),
                            Ok(Ok(())) => {}
                        }
                    }
                    Some(body)
                }
                Some((final_url, _, _)) => {
                    log::debug!("表情响应无效：{final_url}");
                    if dirty {
                        remove_dirty(file).await;
                    }
                    None
                }
                None => {
                    if dirty {
                        remove_dirty(file).await;
                    }
                    None
                }
            }
        }
    }
}

pub async fn get(path: &str) -> Option<Vec<u8>> {
    if path.starts_with(crate::oopz::emoji_font::PUA_PATH_PREFIX) {
        let cp = crate::oopz::emoji_font::parse_pua_path(path)?;
        return crate::oopz::emoji_font::get_png(cp).await;
    }
    let id = id_of(path)?;
    let file = file_of(&id);
    let url = format!("{HOST}{id}.png");
    fetch_cached_image(&id, &url, file, crate::storage::write).await
}

pub fn protocol<R: tauri::Runtime>(builder: tauri::Builder<R>) -> tauri::Builder<R> {
    builder.register_asynchronous_uri_scheme_protocol("emoji", |_ctx, request, responder| {
        let path = request.uri().path().to_owned();
        tauri::async_runtime::spawn(async move {
            let res = match get(&path).await {
                Some(body) => {
                    let ct = image_content_type(&body).unwrap_or("application/octet-stream");
                    tauri::http::Response::builder()
                        .header("Content-Type", ct)
                        .header("Cache-Control", "max-age=31536000, immutable")
                        .header("Access-Control-Allow-Origin", "*")
                        .body(body)
                }
                None => tauri::http::Response::builder()
                    .status(404)
                    .body(Vec::new()),
            };
            if let Ok(r) = res {
                responder.respond(r);
            }
        });
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn id_from_path() {
        assert_eq!(id_of("/100/aB_1.png").as_deref(), Some("100/aB_1"));
        assert_eq!(id_of("/1/22/abc").as_deref(), Some("1/22/abc"));
        assert_eq!(id_of("/../etc/passwd"), None);
        assert_eq!(id_of("/x"), None);
        assert_eq!(id_of("/~oopz/103200.png"), None);
        assert_eq!(id_of("/~oopz/invalid.png"), None);
    }

    #[tokio::test]
    async fn oopz_namespace_rejects_invalid_and_inflight_lease_cleans_up() {
        assert!(get("/~oopz/invalid.png").await.is_none());
        assert!(get("/~oopz/103210.png").await.is_none());
        assert!(get("/~oopz/1/2.png").await.is_none());

        let key = "test-lease-raii-key";
        let lease1 = KeyLockLease::acquire(key);
        let guard1 = lease1.lock().await;
        let waiter = tokio::spawn(async move {
            let lease2 = KeyLockLease::acquire(key);
            let _g2 = lease2.lock().await;
        });
        tokio::task::yield_now().await;
        waiter.abort();
        let _ = waiter.await;
        {
            let map = INFLIGHT.get().unwrap().lock().unwrap();
            assert!(map.contains_key(key));
        }
        drop(guard1);
        drop(lease1);
        {
            let map = INFLIGHT.get().unwrap().lock().unwrap();
            assert!(!map.contains_key(key));
        }
    }

    #[test]
    fn detects_content_type_from_magic_and_rejects_404_raw() {
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\r";
        let gif = b"GIF89a\x01\x00\x01\x00";
        let jpg = b"\xff\xd8\xff\xe0";
        let webp = b"RIFF\x10\x00\x00\x00WEBP";
        assert_eq!(image_content_type(png), Some("image/png"));
        assert_eq!(image_content_type(gif), Some("image/gif"));
        assert_eq!(image_content_type(jpg), Some("image/jpeg"));
        assert_eq!(image_content_type(webp), Some("image/webp"));
        assert_eq!(image_content_type(b"404 not found"), None);
        assert_eq!(image_content_type(b""), None);
        assert!(valid_image_response(
            "https://img.kookapp.cn/emojis/1/a.png",
            "image/png",
            png
        ));
        assert!(!valid_image_response(
            "https://img.kookapp.cn/emojis/1/a.png",
            "image/png",
            b"fake image body"
        ));
        assert!(!valid_image_response(
            "https://img.kookapp.cn/404.raw",
            "image/png",
            png
        ));
        assert!(!valid_image_response(
            "https://img.kookapp.cn/emojis/1/a.png",
            "text/plain",
            b"not found"
        ));
    }

    async fn spawn_mock_emoji_server(
        png_bytes: Vec<u8>,
    ) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            for _ in 0..5 {
                let (mut sock, _) = listener.accept().await.unwrap();
                let mut buf = [0u8; 2048];
                let n = sock.read(&mut buf).await.unwrap();
                let head = String::from_utf8_lossy(&buf[..n]);
                let path = head
                    .lines()
                    .next()
                    .and_then(|l| l.split_whitespace().nth(1))
                    .unwrap_or("");
                let (resp, body): (String, &[u8]) = match path {
                    "/redirect.png" => (
                        format!(
                            "HTTP/1.1 302 Found\r\nLocation: http://{addr}/404.raw\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        ),
                        b"",
                    ),
                    "/404.raw" => (
                        "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 12\r\nConnection: close\r\n\r\n"
                            .to_owned(),
                        b"404 raw text",
                    ),
                    "/text200.png" | "/bad_dirty.png" => (
                        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 22\r\nConnection: close\r\n\r\n"
                            .to_owned(),
                        b"<html>not found</html>",
                    ),
                    _ => (
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            png_bytes.len()
                        ),
                        &png_bytes,
                    ),
                };
                sock.write_all(resp.as_bytes()).await.unwrap();
                if !body.is_empty() {
                    sock.write_all(body).await.unwrap();
                }
            }
        });
        (addr, handle)
    }

    #[tokio::test]
    async fn rejects_404_raw_refetches_and_removes_unrecoverable_dirty_cache() {
        let png: &[u8] = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR";
        let (addr, server) = spawn_mock_emoji_server(png.to_vec()).await;

        let dir =
            std::env::temp_dir().join(format!("cdapp-emoji-cache-test-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let redir_file = dir.join("redir.png");
        let text_file = dir.join("text.png");
        let dirty_file = dir.join("dirty.png");
        let unrecoverable_dirty = dir.join("unrecoverable_dirty.png");
        fs::write(&dirty_file, b"404 dirty cache").unwrap();
        fs::write(&unrecoverable_dirty, b"404 dirty cache").unwrap();

        assert!(
            fetch_cached_image(
                "k-redir",
                &format!("http://{addr}/redirect.png"),
                Some(redir_file.clone()),
                |p, b| fs::write(p, b)
            )
            .await
            .is_none()
        );
        assert!(!redir_file.exists());

        assert!(
            fetch_cached_image(
                "k-text",
                &format!("http://{addr}/text200.png"),
                Some(text_file.clone()),
                |p, b| fs::write(p, b)
            )
            .await
            .is_none()
        );
        assert!(!text_file.exists());

        assert!(
            fetch_cached_image(
                "k-bad-dirty",
                &format!("http://{addr}/bad_dirty.png"),
                Some(unrecoverable_dirty.clone()),
                |p, b| fs::write(p, b)
            )
            .await
            .is_none()
        );
        assert!(!unrecoverable_dirty.exists());

        let got = fetch_cached_image(
            "k-dirty",
            &format!("http://{addr}/good.png"),
            Some(dirty_file.clone()),
            |p, b| fs::write(p, b),
        )
        .await
        .unwrap();
        assert_eq!(got, png);
        assert_eq!(fs::read(&dirty_file).unwrap(), png);

        let _ = fs::remove_dir_all(&dir);
        server.await.unwrap();
    }
}
