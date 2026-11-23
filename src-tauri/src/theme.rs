use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, Theme};

use crate::error::{AppError, AppResult};
use crate::storage;

const FILE: &str = "theme.json";

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Light,
    Dark,
    System,
}

impl Mode {
    fn native(self) -> Option<Theme> {
        match self {
            Self::Light => Some(Theme::Light),
            Self::Dark => Some(Theme::Dark),
            Self::System => None,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Preferences {
    mode: Mode,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct Snapshot {
    pub mode: Mode,
    pub revision: u64,
}

fn parse(bytes: &[u8]) -> Mode {
    serde_json::from_slice::<Preferences>(bytes)
        .unwrap_or_default()
        .mode
}

pub fn init(app: &AppHandle) {
    let mode = storage::read_config(FILE).map_or_else(Mode::default, |bytes| parse(&bytes));
    app.manage(Mutex::new(Snapshot { mode, revision: 0 }));
    app.set_theme(mode.native());
}

pub fn current(app: &AppHandle) -> AppResult<Snapshot> {
    app.state::<Mutex<Snapshot>>()
        .lock()
        .map(|state| *state)
        .map_err(|_| AppError::Other("主题设置不可用".into()))
}

pub fn set(app: &AppHandle, mode: Mode) -> AppResult<Snapshot> {
    let state = app.state::<Mutex<Snapshot>>();
    let mut state = state
        .lock()
        .map_err(|_| AppError::Other("主题设置不可用".into()))?;
    let path =
        storage::config_file(FILE).ok_or_else(|| AppError::Other("数据目录不可用".into()))?;
    let bytes = storage::json_bytes(&serde_json::json!({ "mode": mode }))?;
    storage::write(&path, &bytes)?;
    state.mode = mode;
    state.revision = state.revision.wrapping_add(1);
    app.set_theme(mode.native());
    if let Err(error) = app.emit("theme://changed", *state) {
        log::warn!("主题设置广播失败：{error}");
    }
    Ok(*state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_recovers_from_invalid_preferences() {
        for bytes in [
            b"{}".as_slice(),
            b"broken",
            br#"{"mode":"unknown"}"#,
            br#"{"mode":null}"#,
        ] {
            assert_eq!(parse(bytes), Mode::Light);
        }
        assert_eq!(parse(br#"{"mode":"dark"}"#), Mode::Dark);
        assert_eq!(parse(br#"{"v":1,"mode":"system"}"#), Mode::System);
    }

    #[test]
    fn modes_round_trip_with_version_and_native_system_is_unset() {
        for mode in [Mode::Light, Mode::Dark, Mode::System] {
            let bytes = storage::json_bytes(&serde_json::json!({ "mode": mode })).unwrap();
            assert_eq!(parse(&bytes), mode);
            assert_eq!(
                serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()["v"],
                1
            );
        }
        assert_eq!(Mode::Light.native(), Some(Theme::Light));
        assert_eq!(Mode::Dark.native(), Some(Theme::Dark));
        assert_eq!(Mode::System.native(), None);
    }
}
