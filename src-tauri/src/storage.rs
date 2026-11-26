use std::fs::{self, File};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{OnceLock, RwLock};

use serde::Serialize;

use crate::error::{AppError, AppResult};

mod account;
mod init;
mod migrate;
mod rail;
mod raw;
#[cfg(test)]
mod tests;

pub use self::account::{account_get, account_set};
pub use self::migrate::{relocate, switch};
pub use self::rail::{rail_order_get, rail_order_set};
pub use self::raw::{json_bytes, remove_raw, write, write_raw};

#[cfg(test)]
use self::init::{copy_move_fallback, move_file, write_location, write_marker};
use self::init::{credentials_path_for, open};
#[cfg(test)]
use self::migrate::{checked_target, copy_root, files, install_root, remove_root};

pub(super) const LOCATION: &str = "location.json";
pub(super) const MARKER: &str = "root.json";
pub(super) const LOCK: &str = ".lock";
pub(super) const CREDENTIALS_DIR: &str = "credentials";
pub(super) const LEGACY_CREDENTIALS: &str = "credentials.json";
pub(super) const VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Status {
    Ready,
    Missing,
    Unwritable { message: String },
    Locked,
}

pub struct Storage {
    pub(super) fixed: PathBuf,
    pub(super) default_root: PathBuf,
    pub(super) root: PathBuf,
    pub(super) status: Status,
    pub(super) _lock: Option<File>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Info {
    #[serde(flatten)]
    pub status: Status,
    pub root: String,
    pub default_root: String,
    pub custom: bool,
}

pub(super) static STORAGE: OnceLock<Storage> = OnceLock::new();
pub(super) static GATE: RwLock<()> = RwLock::new(());
pub(super) static FROZEN: AtomicBool = AtomicBool::new(false);

pub fn init(fixed: &std::path::Path, default_root: &std::path::Path, legacy: &std::path::Path) {
    let s = open(fixed, default_root, legacy);
    if s.status != Status::Ready {
        log::warn!("数据目录不可用：{:?}", s.status);
    }
    let _ = STORAGE.set(s);
}

pub(super) fn ready() -> AppResult<&'static Storage> {
    STORAGE
        .get()
        .filter(|s| s.status == Status::Ready)
        .ok_or_else(|| AppError::Other("数据目录不可用".into()))
}

pub(super) fn data_file(dir: &str, name: &str) -> Option<PathBuf> {
    ready().ok().map(|s| s.root.join(dir).join(name))
}

#[must_use]
pub fn config_file(name: &str) -> Option<PathBuf> {
    data_file("config", name)
}

pub(crate) fn read_config(name: &str) -> Option<Vec<u8>> {
    config_file(name).and_then(|path| fs::read(path).ok())
}

#[must_use]
pub fn cache_file(name: &str) -> Option<PathBuf> {
    data_file("cache", name)
}

#[must_use]
pub fn credentials_file(platform: crate::platform::Platform) -> Option<PathBuf> {
    STORAGE
        .get()
        .map(|s| credentials_path_for(&s.fixed, platform))
}

#[must_use]
pub fn info() -> Info {
    STORAGE.get().map_or_else(
        || Info {
            status: Status::Unwritable {
                message: "存储未初始化".into(),
            },
            root: String::new(),
            default_root: String::new(),
            custom: false,
        },
        |s| Info {
            status: s.status.clone(),
            root: s.root.display().to_string(),
            default_root: s.default_root.display().to_string(),
            custom: s.root != s.default_root,
        },
    )
}
