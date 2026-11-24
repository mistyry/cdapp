use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde_json::{Map, Value};

use super::raw::write;
use super::{VERSION, data_file};
use crate::error::{AppError, AppResult};

const ACCOUNT_LIMIT: usize = 256 * 1024;
const ACCOUNT_KEYS: &[&str] = &[
    "emojiRecent",
    "openFolders",
    "peerVolumes",
    "peerDenoise",
    "shareVolumes",
    "shareBeforeMute",
    "shareAudio",
    "stageCollapsed",
];

static ACCOUNT: Mutex<()> = Mutex::new(());

fn account_file(user: &str) -> AppResult<PathBuf> {
    if user.is_empty() || user.len() > 32 || !user.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err(AppError::Other("用户 ID 无效".into()));
    }
    data_file("accounts", user)
        .map(|p| p.join("state.json"))
        .ok_or_else(|| AppError::Other("数据目录不可用".into()))
}

fn read_account(path: &Path) -> Map<String, Value> {
    fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| match v {
            Value::Object(m) => Some(m),
            _ => None,
        })
        .unwrap_or_default()
}

#[allow(clippy::missing_errors_doc)]
pub fn account_get(user: &str) -> AppResult<Value> {
    let path = account_file(user)?;
    let mut m = read_account(&path);
    m.remove("v");
    Ok(Value::Object(m))
}

#[allow(clippy::missing_errors_doc)]
pub fn account_set(user: &str, key: &str, value: Value) -> AppResult<()> {
    if !ACCOUNT_KEYS.contains(&key) {
        return Err(AppError::Other("不支持的状态字段".into()));
    }
    let path = account_file(user)?;
    let _l = ACCOUNT
        .lock()
        .map_err(|_| AppError::Other("存储锁失效".into()))?;
    let mut m = read_account(&path);
    m.insert("v".into(), VERSION.into());
    m.insert(key.into(), value);
    let bytes = serde_json::to_vec(&m)?;
    if bytes.len() > ACCOUNT_LIMIT {
        return Err(AppError::Other("账号状态过大".into()));
    }
    write(&path, &bytes)?;
    Ok(())
}
