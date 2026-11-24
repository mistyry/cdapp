use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::Ordering;

use serde::Serialize;
use serde_json::Value;

use super::{FROZEN, GATE, VERSION};

#[allow(clippy::missing_errors_doc)]
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let _g = GATE.read().map_err(|_| io::Error::other("存储锁失效"))?;
    if FROZEN.load(Ordering::SeqCst) {
        return Err(io::Error::other("数据目录正在迁移"));
    }
    write_raw(path, bytes, false)
}

#[allow(clippy::missing_errors_doc)]
pub fn write_raw(path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    if private {
        std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    }
    #[cfg(not(unix))]
    let _ = private;
    let mut f = opts.open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    drop(f);
    fs::rename(&tmp, path)
}

#[allow(clippy::missing_errors_doc)]
pub fn json_bytes(value: &impl Serialize) -> io::Result<Vec<u8>> {
    let Value::Object(mut value) = serde_json::to_value(value)? else {
        return Err(io::Error::other("存储内容不是 JSON 对象"));
    };
    value.insert("v".into(), VERSION.into());
    Ok(serde_json::to_vec_pretty(&value)?)
}

#[allow(clippy::missing_errors_doc)]
pub fn remove_raw(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}
