use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::migrate::remove_root;
use super::raw::write_raw;
use super::{
    CREDENTIALS_DIR, LEGACY_CREDENTIALS, LOCATION, LOCK, MARKER, Status, Storage, VERSION,
};

#[derive(Default, Serialize, Deserialize)]
struct Location {
    #[serde(default)]
    v: u64,
    #[serde(default)]
    root: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    remove: Option<PathBuf>,
}

pub(super) fn open(fixed: &Path, default_root: &Path, legacy: &Path) -> Storage {
    let loc = read_location(fixed);
    let custom = loc.root.clone().filter(|p| p.is_absolute());
    let root = custom.clone().unwrap_or_else(|| default_root.to_path_buf());
    let mut status = prepare(&root, custom.is_none());
    let mut lock = None;
    if status == Status::Ready {
        match acquire(&root) {
            Ok(f) => lock = Some(f),
            Err(fs::TryLockError::WouldBlock) => status = Status::Locked,
            Err(fs::TryLockError::Error(e)) => {
                status = Status::Unwritable {
                    message: e.to_string(),
                };
            }
        }
    }
    let kook_credentials = credentials_path_for(fixed, crate::platform::Platform::Kook);
    move_file(&fixed.join(LEGACY_CREDENTIALS), &kook_credentials, true);
    move_file(&legacy.join(LEGACY_CREDENTIALS), &kook_credentials, true);
    if status == Status::Ready {
        if let Some(old) = loc.remove.as_deref() {
            if old != root
                && old.join(MARKER).is_file()
                && let Err(e) = remove_root(old)
            {
                log::warn!("旧数据目录删除失败：{e}");
            }
            let _ = write_location(fixed, custom.as_deref());
        }
        move_file(
            &legacy.join("audio.json"),
            &root.join("config").join("audio.json"),
            false,
        );
        move_file(
            &legacy.join("saying.json"),
            &root.join("cache").join("saying.json"),
            false,
        );
    }
    Storage {
        fixed: fixed.to_path_buf(),
        default_root: default_root.to_path_buf(),
        root,
        status,
        _lock: lock,
    }
}

fn read_location(fixed: &Path) -> Location {
    fs::read(fixed.join(LOCATION))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub(super) fn write_location(fixed: &Path, root: Option<&Path>) -> io::Result<()> {
    write_location_full(fixed, root, None)
}

pub(super) fn write_location_full(
    fixed: &Path,
    root: Option<&Path>,
    remove: Option<&Path>,
) -> io::Result<()> {
    let loc = Location {
        v: VERSION,
        root: root.map(Path::to_path_buf),
        remove: remove.map(Path::to_path_buf),
    };
    write_raw(
        &fixed.join(LOCATION),
        &serde_json::to_vec_pretty(&loc)?,
        false,
    )
}

fn prepare(root: &Path, is_default: bool) -> Status {
    if root.join(MARKER).is_file() {
        return Status::Ready;
    }
    if !is_default {
        return Status::Missing;
    }
    match write_marker(root) {
        Ok(()) => Status::Ready,
        Err(e) => Status::Unwritable {
            message: e.to_string(),
        },
    }
}

pub(super) fn write_marker(root: &Path) -> io::Result<()> {
    let created = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let bytes = serde_json::to_vec_pretty(&json!({ "v": VERSION, "created": created }))?;
    write_raw(&root.join(MARKER), &bytes, false)
}

fn acquire(root: &Path) -> Result<File, fs::TryLockError> {
    let f = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join(LOCK))
        .map_err(fs::TryLockError::Error)?;
    f.try_lock()?;
    Ok(f)
}

pub(super) fn move_file(from: &Path, to: &Path, private: bool) {
    if from == to || !from.is_file() {
        return;
    }
    let r = (|| -> io::Result<()> {
        if !to.exists() {
            if let Some(dir) = to.parent() {
                fs::create_dir_all(dir)?;
            }
            if fs::rename(from, to).is_ok() {
                #[cfg(unix)]
                if private {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(to, fs::Permissions::from_mode(0o600))?;
                }
                return Ok(());
            }
            return copy_move_fallback(from, to, private);
        }
        fs::remove_file(from)
    })();
    if let Err(e) = r {
        log::warn!("旧文件迁移失败：{e}");
    }
}

pub(super) fn copy_move_fallback(from: &Path, to: &Path, private: bool) -> io::Result<()> {
    let bytes = fs::read(from)?;
    write_raw(to, &bytes, private)?;
    fs::remove_file(from)
}

pub(super) fn credentials_path_for(fixed: &Path, platform: crate::platform::Platform) -> PathBuf {
    fixed
        .join(CREDENTIALS_DIR)
        .join(format!("{}.json", platform.key()))
}
