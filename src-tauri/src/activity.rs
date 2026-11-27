mod catalog;
mod collector;
mod custom;
mod music;
mod ops;
mod store;
mod sync;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_catalog;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use tauri::{AppHandle, Manager};

use crate::activity::ops::ActivityHost;
use crate::activity::store::ActivityStoreData;
use crate::activity::sync::KookClient;
use crate::commands::AppState;
use crate::error::{AppError, AppResult};
use crate::kook::api::Api as KookApi;
use crate::platform::Platform;
pub use custom::{CustomActivityItem, RunningAppCandidate};
pub use store::ActivityPrefs;
pub use sync::{ActivityRuntime, ActivityStatus};

pub fn init(app: &AppHandle) {
    let data = store::load_data();
    let (runtime, stop_rx) = ActivityRuntime::new(data);
    app.manage(runtime);
    if let Some(state) = app.try_state::<Mutex<AppState>>()
        && let Ok(mut s) = state.lock()
    {
        let handle = app.clone();
        s.on_kook_expired = Some(Arc::new(move || {
            if current_kook_token(&handle).is_none()
                && let Some(rt) = handle.try_state::<ActivityRuntime>()
            {
                rt.clear_kook_expired();
            }
            wake(&handle);
        }));
    }
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        sync::run_loop(handle, stop_rx).await;
    });
}

pub fn prefs(app: &AppHandle) -> AppResult<ActivityPrefs> {
    app.state::<ActivityRuntime>()
        .store
        .lock()
        .map(|d| d.prefs)
        .map_err(|_| AppError::Other("动态状态设置不可用".into()))
}

pub fn set_prefs(app: &AppHandle, next: ActivityPrefs) -> AppResult<ActivityPrefs> {
    let rt = app.state::<ActivityRuntime>();
    {
        let mut guard = rt
            .store
            .lock()
            .map_err(|_| AppError::Other("动态状态设置不可用".into()))?;
        let mut candidate = guard.clone();
        candidate.prefs = next;
        store::save_data(&candidate)?;
        guard.prefs = next;
    }
    rt.wake.notify_one();
    Ok(next)
}

pub fn status(app: &AppHandle) -> AppResult<ActivityStatus> {
    app.state::<ActivityRuntime>()
        .status
        .lock()
        .map(|s| s.clone())
        .map_err(|_| AppError::Other("动态状态不可用".into()))
}

pub fn wake(app: &AppHandle) {
    if let Some(rt) = app.try_state::<ActivityRuntime>() {
        rt.wake.notify_one();
    }
}

pub async fn clear_platform(app: &AppHandle, platform: Platform) {
    if let Some(rt) = app.try_state::<ActivityRuntime>() {
        rt.clear_platform(app, platform).await;
    }
}

pub async fn clear_kook_on_logout<R, F>(app: &AppHandle, reset_state: F) -> R
where
    F: FnOnce() -> (Option<String>, Option<String>, bool, R),
{
    if let Some(rt) = app.try_state::<ActivityRuntime>() {
        rt.clear_kook_on_logout(reset_state).await
    } else {
        reset_state().3
    }
}

pub async fn shutdown(app: &AppHandle) {
    if let Some(rt) = app.try_state::<ActivityRuntime>() {
        rt.clear_all(app).await;
    }
}

fn current_kook_token(app: &AppHandle) -> Option<String> {
    app.try_state::<Mutex<AppState>>()
        .and_then(|state| state.lock().ok().and_then(|s| s.token.clone()))
}

struct AppHost<'a> {
    app: &'a AppHandle,
    rt: &'a ActivityRuntime,
}

impl ActivityHost for AppHost<'_> {
    fn runtime(&self) -> &ActivityRuntime {
        self.rt
    }

    fn kook_token(&self) -> Option<String> {
        current_kook_token(self.app)
    }

    fn make_kook_client(&self, token: &str) -> AppResult<Arc<dyn KookClient>> {
        Ok(Arc::new(KookApi::new(Some(token.to_owned()))?))
    }

    fn expire_kook(&self, token: &str, msg: &str, emit_event: bool) {
        if crate::commands::expire(&self.app.state::<Mutex<AppState>>(), token) {
            crate::commands::stop_voice_for(self.app, Some(Platform::Kook));
            if emit_event {
                let _ =
                    crate::commands::emit_session_expired(self.app, Platform::Kook, msg.to_owned());
            }
        }
    }

    async fn mutate_store<F>(&self, f: F) -> AppResult<()>
    where
        F: FnOnce(&mut ActivityStoreData) -> bool + Send + 'static,
    {
        let handle = self.app.clone();
        tauri::async_runtime::spawn_blocking(move || -> AppResult<()> {
            let rt = handle.state::<ActivityRuntime>();
            let mut guard = rt
                .store
                .lock()
                .map_err(|_| AppError::Other("动态状态设置不可用".into()))?;
            let mut candidate = guard.clone();
            if f(&mut candidate) {
                store::save_data(&candidate)?;
                *guard = candidate;
            }
            Ok(())
        })
        .await
        .map_err(|e| AppError::Other(e.to_string()))?
    }

    async fn collect_visible_stems(&self) -> AppResult<HashSet<String>> {
        tauri::async_runtime::spawn_blocking(collector::collect_visible_stems)
            .await
            .map_err(|e| AppError::Other(e.to_string()))
    }
}

pub async fn running_processes(app: &AppHandle) -> AppResult<Vec<RunningAppCandidate>> {
    let rt = app.state::<ActivityRuntime>();
    let token = current_kook_token(app);
    let kook_cat = {
        let sink = rt.kook.lock().await;
        sink.catalog_for_token(token.as_deref()).unwrap_or_default()
    };
    let oopz_cat = {
        let sink = rt.oopz.lock().await;
        sink.catalog_snapshot()
    };
    tauri::async_runtime::spawn_blocking(move || {
        collector::collect_running_candidates(|proc_info| {
            kook_cat
                .official_name_for_process(proc_info)
                .or_else(|| oopz_cat.official_name_for_process(proc_info))
        })
    })
    .await
    .map_err(|e| AppError::Other(e.to_string()))
}

pub async fn custom_games(app: &AppHandle) -> AppResult<Vec<CustomActivityItem>> {
    let rt = app.state::<ActivityRuntime>();
    let host = AppHost { app, rt: &rt };
    ops::custom_games(&host).await
}

pub async fn save_custom_game(
    app: &AppHandle,
    process_name: String,
    display_name: String,
    preserve_hidden: bool,
) -> AppResult<Vec<CustomActivityItem>> {
    let rt = app.state::<ActivityRuntime>();
    let host = AppHost { app, rt: &rt };
    ops::save_custom_game(&host, process_name, display_name, preserve_hidden).await
}

pub async fn set_custom_game_hidden(
    app: &AppHandle,
    process_name: String,
    hidden: bool,
) -> AppResult<Vec<CustomActivityItem>> {
    let rt = app.state::<ActivityRuntime>();
    let host = AppHost { app, rt: &rt };
    ops::set_custom_game_hidden(&host, process_name, hidden).await
}

pub async fn delete_custom_game(
    app: &AppHandle,
    process_name: String,
) -> AppResult<Vec<CustomActivityItem>> {
    let rt = app.state::<ActivityRuntime>();
    let host = AppHost { app, rt: &rt };
    ops::delete_custom_game(&host, process_name).await
}
