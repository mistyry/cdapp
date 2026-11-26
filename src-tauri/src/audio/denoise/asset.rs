use std::sync::OnceLock;
use std::time::Duration;

use sha2::{Digest, Sha256};

use crate::error::{AppError, AppResult};

const URL: &str = "https://web.oopz.cn/rtc/v2/agora_plugin/external/ai_denoiser_module_simd.wasm";
const FILE: &str = "denoise/ai_denoiser_module_simd.wasm";
const SHA256: &str = "0aedcf6b73202acb8a6d842b3ca2df6867b3c34ff74719458a4d5cd203f94bbb";
const TIMEOUT: Duration = Duration::from_secs(60);

static SYNC_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

fn sha_ok(bytes: &[u8]) -> bool {
    let d = Sha256::digest(bytes);
    let hex = d.iter().fold(String::new(), |mut acc, b| {
        use std::fmt::Write;
        let _ = write!(acc, "{b:02x}");
        acc
    });
    hex == SHA256
}

fn source() -> String {
    #[cfg(feature = "test-media")]
    if let Ok(v) = std::env::var("CDAPP_DENOISE_URL") {
        return v;
    }
    URL.to_owned()
}

#[allow(clippy::missing_errors_doc)]
pub async fn sync() -> AppResult<()> {
    let lock = SYNC_LOCK.get_or_init(|| tokio::sync::Mutex::new(()));
    let _guard = lock.lock().await;
    if super::ready() {
        return Ok(());
    }
    let path =
        crate::storage::cache_file(FILE).ok_or_else(|| AppError::Other("数据目录不可用".into()))?;
    let cached = tokio::fs::read(&path).await.ok().filter(|b| sha_ok(b));
    let bytes = if let Some(b) = cached {
        b
    } else {
        let http = reqwest::Client::builder().timeout(TIMEOUT).build()?;
        let b = http
            .get(source())
            .send()
            .await?
            .error_for_status()?
            .bytes()
            .await?
            .to_vec();
        if !sha_ok(&b) {
            return Err(AppError::Other("降噪模块校验失败".into()));
        }
        let (p, data) = (path.clone(), b.clone());
        tauri::async_runtime::spawn_blocking(move || crate::storage::write(&p, &data))
            .await
            .map_err(|e| AppError::Other(e.to_string()))??;
        b
    };
    tauri::async_runtime::spawn_blocking(move || super::prepare(&bytes))
        .await
        .map_err(|e| AppError::Other(e.to_string()))?
        .map_err(|e| AppError::Other(format!("降噪模块编译失败：{e:#}")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_wrong_hash() {
        assert!(!super::sha_ok(b"x"));
    }
}
