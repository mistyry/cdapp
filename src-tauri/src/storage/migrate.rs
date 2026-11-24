use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use super::init::{write_location, write_location_full};
use super::{
    CREDENTIALS_DIR, FROZEN, GATE, LEGACY_CREDENTIALS, LOCATION, LOCK, MARKER, STORAGE, Storage,
    ready,
};
use crate::error::{AppError, AppResult};

#[allow(clippy::missing_errors_doc)]
pub fn relocate(target: &Path) -> AppResult<()> {
    let s = ready()?;
    let target = checked_target(&s.root, target)?;
    let _g = GATE
        .write()
        .map_err(|_| AppError::Other("存储锁失效".into()))?;
    if FROZEN.load(Ordering::SeqCst) {
        return Err(AppError::Other("数据目录正在迁移".into()));
    }
    if target.join(MARKER).is_file() {
        write_location(&s.fixed, as_custom(s, &target))?;
    } else {
        install_root(&s.root, &target)?;
        write_location_full(&s.fixed, as_custom(s, &target), Some(&s.root))?;
    }
    FROZEN.store(true, Ordering::SeqCst);
    Ok(())
}

#[allow(clippy::missing_errors_doc)]
pub fn switch(target: Option<&Path>) -> AppResult<()> {
    let s = STORAGE
        .get()
        .ok_or_else(|| AppError::Other("存储未初始化".into()))?;
    let root = match target {
        Some(t) => {
            let t = fs::canonicalize(t)?;
            if !t.join(MARKER).is_file() {
                return Err(AppError::Other("所选文件夹不是 cdapp 数据目录".into()));
            }
            as_custom(s, &t).map(Path::to_path_buf)
        }
        None => None,
    };
    write_location(&s.fixed, root.as_deref())?;
    Ok(())
}

fn as_custom<'a>(s: &Storage, target: &'a Path) -> Option<&'a Path> {
    let default = fs::canonicalize(&s.default_root).unwrap_or_else(|_| s.default_root.clone());
    (target != default).then_some(target)
}

pub(super) fn checked_target(root: &Path, target: &Path) -> AppResult<PathBuf> {
    if !target.is_absolute() {
        return Err(AppError::Other("请选择完整的文件夹路径".into()));
    }
    let target = if target.exists() {
        fs::canonicalize(target)?
    } else {
        let parent = target
            .parent()
            .ok_or_else(|| AppError::Other("无法使用该位置".into()))?;
        fs::canonicalize(parent)?.join(target.file_name().unwrap_or_default())
    };
    let root = fs::canonicalize(root)?;
    if target == root {
        return Err(AppError::Other("已是当前数据位置".into()));
    }
    if target.starts_with(&root) || root.starts_with(&target) {
        return Err(AppError::Other("新位置不能与当前位置互相包含".into()));
    }
    Ok(target)
}

fn empty_target(target: &Path) -> AppResult<bool> {
    match fs::read_dir(target) {
        Ok(mut entries) => {
            if entries.next().transpose()?.is_some() {
                return Err(AppError::Other("所选文件夹不为空".into()));
            }
            Ok(true)
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

pub(super) fn install_root(from: &Path, to: &Path) -> AppResult<()> {
    empty_target(to)?;
    let parent = to
        .parent()
        .ok_or_else(|| AppError::Other("无法使用该位置".into()))?;
    let staged = tempfile::Builder::new()
        .prefix(".cdapp-migrate-")
        .tempdir_in(parent)?;
    copy_root(from, staged.path())?;
    if empty_target(to)? {
        fs::remove_dir(to)?;
    }
    fs::rename(staged.path(), to)?;
    let _ = staged.keep();
    Ok(())
}

pub(super) fn copy_root(from: &Path, to: &Path) -> AppResult<()> {
    let list = files(from)?;
    fs::create_dir_all(to)?;
    for (rel, size) in &list {
        if [LOCK, MARKER, LOCATION, LEGACY_CREDENTIALS]
            .iter()
            .any(|n| rel == Path::new(n))
            || rel.starts_with(CREDENTIALS_DIR)
        {
            continue;
        }
        let dst = to.join(rel);
        if let Some(dir) = dst.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::copy(from.join(rel), &dst)?;
        if fs::metadata(&dst)?.len() != *size {
            return Err(AppError::Other("复制校验失败".into()));
        }
    }
    fs::copy(from.join(MARKER), to.join(MARKER))?;
    Ok(())
}

pub(super) fn remove_root(root: &Path) -> io::Result<()> {
    for dir in ["config", "accounts", "cache"] {
        match fs::remove_dir_all(root.join(dir)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    for file in [LOCK, MARKER] {
        let _ = fs::remove_file(root.join(file));
    }
    let _ = fs::remove_dir(root);
    Ok(())
}

pub(super) fn files(dir: &Path) -> io::Result<Vec<(PathBuf, u64)>> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(PathBuf, u64)>) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let meta = fs::symlink_metadata(entry.path())?;
            if meta.is_dir() {
                walk(base, &entry.path(), out)?;
            } else if meta.is_file() {
                let path = entry.path();
                let rel = path.strip_prefix(base).map_err(io::Error::other)?;
                out.push((rel.to_path_buf(), meta.len()));
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out)?;
    Ok(out)
}
