mod sbix;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::fs;
use std::future::Future;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::Value;

pub(crate) use self::sbix::extract_pua_pngs;
use self::sbix::is_png;

pub(crate) const PUA_START: u32 = 0x0010_3200;
pub(crate) const PUA_END: u32 = 0x0010_320F;
pub(crate) const PUA_PATH_PREFIX: &str = "/~oopz/";

const WEB_ROOT: &str = "https://web.oopz.cn/";
const FALLBACK_URL: &str = "https://web.oopz.cn/assets/202611/fonts/emoji.ttf";
const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
const FAIL_COOLDOWN: Duration = Duration::from_secs(60);
const FETCH_COOLDOWN: Duration = Duration::from_secs(300);
const MAX_TEXT_BYTES: usize = 1024 * 1024;
const MAX_FONT_BYTES: usize = 8 * 1024 * 1024;
const MAX_REDIRECTS: usize = 5;

#[derive(Default)]
struct FetchState {
    failed_at: Option<Instant>,
    fetched_at: Option<Instant>,
    mem: HashMap<u32, Vec<u8>>,
}

static FETCH_LOCK: OnceLock<tokio::sync::Mutex<FetchState>> = OnceLock::new();

#[must_use]
pub(crate) fn parse_pua_path(path: &str) -> Option<u32> {
    let hex = path.strip_prefix(PUA_PATH_PREFIX)?.strip_suffix(".png")?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let cp = u32::from_str_radix(hex, 16).ok()?;
    (PUA_START..=PUA_END).contains(&cp).then_some(cp)
}

#[must_use]
pub(crate) fn oopz_pua_name(cp: u32) -> Option<&'static str> {
    match cp {
        0x0010_3200 => Some("无语"),
        0x0010_3201 => Some("皱眉看手机"),
        0x0010_3202 => Some("黑人问号"),
        0x0010_3203 => Some("爱心脸"),
        0x0010_3204 => Some("捂嘴哭"),
        0x0010_3205 => Some("捂脸哭"),
        0x0010_3206 => Some("苦笑"),
        0x0010_3207 => Some("笑喷"),
        0x0010_3208 => Some("捂嘴笑"),
        0x0010_320A => Some("叹气"),
        0x0010_320B => Some("无语流汗"),
        0x0010_320C => Some("疑问"),
        0x0010_320D => Some("暗中观察"),
        0x0010_320E => Some("捂脸"),
        0x0010_320F => Some("狗头"),
        _ => None,
    }
}

#[must_use]
pub(crate) fn is_private_use_cp(cp: u32) -> bool {
    matches!(
        cp,
        0xE000..=0xF8FF | 0x000F_0000..=0x000F_FFFD | 0x0010_0000..=0x0010_FFFD
    )
}

fn cache_path(cp: u32) -> Option<PathBuf> {
    crate::storage::cache_file(&format!("emojis/oopz/{cp:06x}.png"))
}

fn is_allowed_oopz_url(url: &reqwest::Url) -> bool {
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let lower = host.to_ascii_lowercase();
    lower == "oopz.cn"
        || (lower.ends_with(".oopz.cn")
            && lower.len() > ".oopz.cn".len()
            && !lower.starts_with('.')
            && !lower.contains(".."))
}

fn is_allowed_oopz_url_str(raw: &str) -> bool {
    reqwest::Url::parse(raw).is_ok_and(|u| is_allowed_oopz_url(&u))
}

fn oopz_redirect_policy() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() > MAX_REDIRECTS {
            attempt.error("重定向次数过多")
        } else if is_allowed_oopz_url(attempt.url()) {
            attempt.follow()
        } else {
            attempt.error("禁止重定向至非 OOPZ 域名")
        }
    })
}

async fn read_bounded_bytes(mut resp: reqwest::Response, max_bytes: usize) -> Option<Vec<u8>> {
    let limit_u64 = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    if resp.content_length().is_some_and(|n| n > limit_u64) {
        return None;
    }
    let cap = resp
        .content_length()
        .and_then(|n| usize::try_from(n).ok())
        .map_or(0, |n| n.min(max_bytes).min(64 * 1024));
    let mut buf = Vec::with_capacity(cap);
    while let Some(chunk) = resp.chunk().await.ok()? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return None;
        }
        buf.extend_from_slice(&chunk);
    }
    Some(buf)
}

async fn read_bounded_text(resp: reqwest::Response, max_bytes: usize) -> Option<String> {
    let bytes = read_bounded_bytes(resp, max_bytes).await?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

fn extract_web_ver(html: &str) -> Option<String> {
    let mut rest = html;
    while let Some(pos) = rest.find("web/") {
        let after = &rest[pos + 4..];
        if let Some(slash) = after.find('/') {
            let ver = &after[..slash];
            if (4..=64).contains(&ver.len())
                && ver != "assets"
                && ver
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
            {
                return Some(ver.to_owned());
            }
        }
        rest = after;
    }
    None
}

fn parse_manifest_emoji_url(raw: &str, ver: &str) -> Option<String> {
    let list: Value = serde_json::from_str(raw).ok()?;
    let entries = list.as_array()?;
    for entry in entries {
        if entry.get("family").and_then(Value::as_str) != Some("app_emoji") {
            continue;
        }
        let Some(fonts) = entry.get("fonts").and_then(Value::as_array) else {
            continue;
        };
        for font in fonts {
            let Some(asset) = font.get("asset").and_then(Value::as_str) else {
                continue;
            };
            if asset.len() <= 512 && !asset.chars().any(char::is_whitespace) {
                if asset.starts_with("https://") {
                    if is_allowed_oopz_url_str(asset) {
                        return Some(asset.to_owned());
                    }
                    continue;
                }
                if !asset.contains("..")
                    && asset.bytes().all(|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/')
                    })
                {
                    let trimmed = asset.trim_start_matches('/');
                    let candidate = format!("{WEB_ROOT}web/{ver}/assets/{trimmed}");
                    if is_allowed_oopz_url_str(&candidate) {
                        return Some(candidate);
                    }
                }
            }
        }
    }
    None
}

async fn discover_font_url(http: &reqwest::Client) -> Option<String> {
    let html_resp = http
        .get(WEB_ROOT)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let html = read_bounded_text(html_resp, MAX_TEXT_BYTES).await?;
    let ver = extract_web_ver(&html)?;
    let manifest_url = format!("{WEB_ROOT}web/{ver}/assets/FontManifest.json");
    let manifest_resp = http
        .get(&manifest_url)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?;
    let manifest_text = read_bounded_text(manifest_resp, MAX_TEXT_BYTES).await?;
    parse_manifest_emoji_url(&manifest_text, &ver)
}

async fn fetch_font_and_extract(
    http: &reqwest::Client,
    url: &str,
) -> Option<HashMap<u32, Vec<u8>>> {
    if !is_allowed_oopz_url_str(url) {
        return None;
    }
    let resp = http.get(url).send().await.ok()?.error_for_status().ok()?;
    let bytes = read_bounded_bytes(resp, MAX_FONT_BYTES).await?;
    if bytes.is_empty() {
        return None;
    }
    let extracted = extract_pua_pngs(&bytes);
    (!extracted.is_empty()).then_some(extracted)
}

async fn download_and_extract() -> Option<HashMap<u32, Vec<u8>>> {
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .redirect(oopz_redirect_policy())
        .build()
        .ok()?;
    if let Some(discovered) = discover_font_url(&http).await {
        if let Some(found) = fetch_font_and_extract(&http, &discovered).await {
            return Some(found);
        }
        if discovered == FALLBACK_URL {
            return None;
        }
    }
    fetch_font_and_extract(&http, FALLBACK_URL).await
}

async fn read_cached_png(cp: u32) -> Option<Vec<u8>> {
    let path = cache_path(cp)?;
    tauri::async_runtime::spawn_blocking(move || match fs::read(&path) {
        Ok(b) if is_png(&b) => Some(b),
        Ok(_) => {
            let _ = fs::remove_file(&path);
            None
        }
        Err(_) => None,
    })
    .await
    .ok()
    .flatten()
}

async fn resolve_with_state<F, Fut>(
    state: &mut FetchState,
    cp: u32,
    download: F,
) -> (Option<Vec<u8>>, Vec<(PathBuf, Vec<u8>)>)
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = Option<HashMap<u32, Vec<u8>>>>,
{
    if let Some(hit) = state.mem.get(&cp) {
        return (Some(hit.clone()), Vec::new());
    }
    if state.failed_at.is_some_and(|t| t.elapsed() < FAIL_COOLDOWN) {
        return (None, Vec::new());
    }
    if state
        .fetched_at
        .is_some_and(|t| t.elapsed() < FETCH_COOLDOWN)
    {
        return (None, Vec::new());
    }
    let Some(extracted) = download().await else {
        state.failed_at = Some(Instant::now());
        log::debug!("OOPZ 表情字体获取失败");
        return (None, Vec::new());
    };
    state.failed_at = None;
    state.fetched_at = Some(Instant::now());
    let to_write: Vec<(PathBuf, Vec<u8>)> = extracted
        .iter()
        .filter_map(|(&k, v)| cache_path(k).map(|p| (p, v.clone())))
        .collect();
    for (k, v) in extracted {
        state.mem.insert(k, v);
    }
    (state.mem.get(&cp).cloned(), to_write)
}

pub(crate) async fn get_png(cp: u32) -> Option<Vec<u8>> {
    if !(PUA_START..=PUA_END).contains(&cp) {
        return None;
    }
    if let Some(cached) = read_cached_png(cp).await {
        return Some(cached);
    }
    let lock = FETCH_LOCK.get_or_init(|| tokio::sync::Mutex::new(FetchState::default()));
    let mut state = lock.lock().await;
    if let Some(hit) = state.mem.get(&cp) {
        return Some(hit.clone());
    }
    if let Some(cached) = read_cached_png(cp).await {
        state.mem.insert(cp, cached.clone());
        return Some(cached);
    }
    let (result, to_write) = resolve_with_state(&mut state, cp, download_and_extract).await;
    drop(state);
    if !to_write.is_empty() {
        let _ = tauri::async_runtime::spawn_blocking(move || {
            for (path, body) in to_write {
                if let Err(e) = crate::storage::write(&path, &body) {
                    log::debug!("OOPZ 表情缓存写入失败：{e}");
                }
            }
        })
        .await;
    }
    result
}
