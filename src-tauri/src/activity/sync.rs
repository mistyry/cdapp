mod kook;
mod oopz;
mod state;
#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_custom;
#[cfg(test)]
mod tests_lifecycle;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::{AppHandle, Manager};
use tokio::sync::{Notify, watch};

use self::kook::KookAuthState;
pub(crate) use self::kook::KookClient;
#[cfg(test)]
pub(super) use self::kook::KookSink;
#[cfg(not(test))]
use self::kook::KookSink;
use self::oopz::OopzSink;
pub use self::state::{ActiveGameProcesses, ActivityStatus};
use self::state::{PlatformOutcome, SinkSyncResult, apply_sync_status};
use super::collector::{SystemSnapshot, collect_snapshot};
use super::store::{ActivityPrefs, ActivityStoreData, CustomActivityRule};
use crate::commands::AppState;
use crate::kook::api::Api as KookApi;
use crate::platform::Platform;

const POLL_INTERVAL: Duration = Duration::from_secs(15);
const COLLECT_TIMEOUT: Duration = Duration::from_secs(6);
pub(super) const CATALOG_RETRY_COOLDOWN: Duration = Duration::from_secs(60);
const CLEAR_TIMEOUT: Duration = Duration::from_secs(3);

pub(super) fn bump_gen(tx: &watch::Sender<u64>) {
    tx.send_modify(|g| {
        *g = g.wrapping_add(1);
    });
}

pub(super) async fn run_cancelable<T, F>(gen_rx: &mut watch::Receiver<u64>, fut: F) -> Option<T>
where
    F: std::future::Future<Output = T>,
{
    tokio::select! {
        biased;
        _ = gen_rx.changed() => None,
        res = fut => Some(res),
    }
}

pub(super) fn sanitize_snapshot_for_prefs(
    first_seen: &mut HashMap<String, i64>,
    prefs: ActivityPrefs,
    snapshot: &mut SystemSnapshot,
) {
    if !prefs.active() {
        first_seen.clear();
        *snapshot = SystemSnapshot::default();
        return;
    }
    if !prefs.detect_music {
        snapshot.music = None;
    }
    if !prefs.detect_game {
        snapshot.processes.clear();
    }
}

pub(super) async fn collect_or_skip<F>(
    first_seen: &mut HashMap<String, i64>,
    prefs: ActivityPrefs,
    timeout: Duration,
    stop_rx: &mut watch::Receiver<bool>,
    collect_fn: F,
) -> Option<Option<SystemSnapshot>>
where
    F: FnOnce(&mut HashMap<String, i64>, bool, bool) -> SystemSnapshot + Send + 'static,
{
    if !prefs.active() {
        first_seen.clear();
        return Some(Some(SystemSnapshot::default()));
    }
    let mut map = first_seen.clone();
    let handle = tauri::async_runtime::spawn_blocking(move || {
        let snap = collect_fn(&mut map, prefs.detect_game, prefs.detect_music);
        (map, snap)
    });
    let collected = tokio::select! {
        _ = stop_rx.changed() => return None,
        res = tokio::time::timeout(timeout, handle) => res,
    };
    match collected {
        Ok(Ok((map, snap))) => {
            *first_seen = map;
            Some(Some(snap))
        }
        Ok(Err(e)) => {
            log::warn!("本机动态采集失败：{e}");
            Some(None)
        }
        Err(_) => {
            log::warn!("本机动态采集超时");
            Some(None)
        }
    }
}

pub(super) async fn run_bounded<F>(timeout: Duration, fut: F) -> bool
where
    F: std::future::Future<Output = ()>,
{
    tokio::time::timeout(timeout, fut).await.is_ok()
}

pub(super) async fn join_bounded<F1, F2>(timeout: Duration, f1: F1, f2: F2) -> (bool, bool)
where
    F1: std::future::Future<Output = ()>,
    F2: std::future::Future<Output = ()>,
{
    tokio::join!(run_bounded(timeout, f1), run_bounded(timeout, f2))
}

pub struct ActivityRuntime {
    pub store: Mutex<ActivityStoreData>,
    pub status: Mutex<ActivityStatus>,
    pub active_game_processes: Mutex<ActiveGameProcesses>,
    pub wake: Arc<Notify>,
    pub stop: watch::Sender<bool>,
    kook_gen: watch::Sender<u64>,
    oopz_gen: watch::Sender<u64>,
    pub(crate) kook: tokio::sync::Mutex<KookSink>,
    pub(crate) oopz: tokio::sync::Mutex<OopzSink>,
}

impl ActivityRuntime {
    #[must_use]
    pub fn new(store: ActivityStoreData) -> (Self, watch::Receiver<bool>) {
        let (stop, stop_rx) = watch::channel(false);
        let (kook_gen, _) = watch::channel(0u64);
        let (oopz_gen, _) = watch::channel(0u64);
        let rt = Self {
            store: Mutex::new(store),
            status: Mutex::new(ActivityStatus::default()),
            active_game_processes: Mutex::new(ActiveGameProcesses::default()),
            wake: Arc::new(Notify::new()),
            stop,
            kook_gen,
            oopz_gen,
            kook: tokio::sync::Mutex::new(KookSink::default()),
            oopz: tokio::sync::Mutex::new(OopzSink::default()),
        };
        (rt, stop_rx)
    }

    pub async fn clear_platform(&self, app: &AppHandle, platform: Platform) {
        match platform {
            Platform::Kook => {
                bump_gen(&self.kook_gen);
                let _ = run_bounded(CLEAR_TIMEOUT, async {
                    let mut sink = self.kook.lock().await;
                    sink.clear(app).await;
                })
                .await;
            }
            Platform::Oopz => {
                bump_gen(&self.oopz_gen);
                let _ = run_bounded(CLEAR_TIMEOUT, async {
                    let mut sink = self.oopz.lock().await;
                    sink.clear(app).await;
                })
                .await;
            }
        }
        if let Ok(mut st) = self.status.lock() {
            match platform {
                Platform::Kook => st.kook_published = None,
                Platform::Oopz => st.oopz_published = None,
            }
        }
        if let Ok(mut active) = self.active_game_processes.lock() {
            match platform {
                Platform::Kook => active.kook = None,
                Platform::Oopz => active.oopz = None,
            }
        }
    }

    pub fn clear_kook_expired(&self) {
        bump_gen(&self.kook_gen);
        if let Ok(mut st) = self.status.lock() {
            st.kook_published = None;
        }
        if let Ok(mut active) = self.active_game_processes.lock() {
            active.kook = None;
        }
    }

    pub async fn clear_kook_on_logout<R, F>(&self, reset_state: F) -> R
    where
        F: FnOnce() -> (Option<String>, Option<String>, bool, R),
    {
        self.clear_kook_on_logout_with(reset_state, |tok| {
            Ok(Arc::new(KookApi::new(Some(tok.to_owned()))?))
        })
        .await
    }

    pub(super) async fn clear_kook_on_logout_with<R, F, M>(
        &self,
        reset_state: F,
        make_client: M,
    ) -> R
    where
        F: FnOnce() -> (Option<String>, Option<String>, bool, R),
        M: FnOnce(&str) -> crate::error::AppResult<Arc<dyn KookClient>>,
    {
        bump_gen(&self.kook_gen);
        let (target, out) = {
            let mut sink = self.kook.lock().await;
            let (token, session_id, token_cleared, out) = reset_state();
            let target = if token_cleared {
                let auth = match (token, session_id) {
                    (Some(token), Some(session_id)) => KookAuthState::Ready { token, session_id },
                    (Some(token), None) => KookAuthState::Disconnected { token },
                    (None, _) => KookAuthState::LoggedOut,
                };
                let target = sink.take_clear_and_reset(auth, make_client);
                sink.reset_all();
                if let Ok(mut st) = self.status.lock() {
                    st.kook_published = None;
                }
                if let Ok(mut active) = self.active_game_processes.lock() {
                    active.kook = None;
                }
                target
            } else {
                None
            };
            (target, out)
        };
        self.wake.notify_one();
        if let Some((client, sid, had_game, had_music)) = target {
            let _ = run_bounded(CLEAR_TIMEOUT, async {
                if had_game && let Err(e) = client.set_game_activity(0, &sid).await {
                    log::warn!("清理 KOOK 游戏动态失败：{e}");
                }
                if had_music && let Err(e) = client.clear_music_activity(&sid).await {
                    log::warn!("清理 KOOK 音乐动态失败：{e}");
                }
            })
            .await;
        }
        out
    }

    pub async fn clear_all(&self, app: &AppHandle) {
        bump_gen(&self.kook_gen);
        bump_gen(&self.oopz_gen);
        let _ = self.stop.send(true);
        self.wake.notify_one();
        let _ = join_bounded(
            CLEAR_TIMEOUT,
            async {
                let mut sink = self.kook.lock().await;
                sink.clear(app).await;
            },
            async {
                let mut sink = self.oopz.lock().await;
                sink.clear(app).await;
            },
        )
        .await;
        if let Ok(mut st) = self.status.lock() {
            *st = ActivityStatus::default();
        }
        if let Ok(mut active) = self.active_game_processes.lock() {
            *active = ActiveGameProcesses::default();
        }
    }
}

fn oopz_logged_in(app: &AppHandle) -> bool {
    let state = app.state::<Mutex<AppState>>();
    state.lock().is_ok_and(|s| s.oopz.is_some())
}

fn platform_auth_snapshot(app: &AppHandle) -> (KookAuthState, bool) {
    let state = app.state::<Mutex<AppState>>();
    let Ok(s) = state.lock() else {
        return (KookAuthState::LoggedOut, false);
    };
    let kook = match (s.token.clone(), s.session_id.clone()) {
        (Some(token), Some(session_id)) => KookAuthState::Ready { token, session_id },
        (Some(token), None) => KookAuthState::Disconnected { token },
        (None, _) => KookAuthState::LoggedOut,
    };
    (kook, s.oopz.is_some())
}

fn read_store_snapshot(rt: &ActivityRuntime) -> (ActivityPrefs, Vec<CustomActivityRule>) {
    rt.store.lock().map_or_else(
        |_| (ActivityPrefs::default(), Vec::new()),
        |d| (d.prefs, d.custom_games.clone()),
    )
}

async fn reset_sinks_when_idle(app: &AppHandle) {
    let rt = app.state::<ActivityRuntime>();
    let kook_fut = async {
        let mut sink = rt.kook.lock().await;
        match KookSink::auth_state(app) {
            KookAuthState::LoggedOut => sink.reset_all(),
            KookAuthState::Disconnected { token } => sink.on_disconnected(&token),
            KookAuthState::Ready { .. } => {}
        }
    };
    let oopz_fut = async {
        let mut sink = rt.oopz.lock().await;
        if !oopz_logged_in(app) {
            sink.reset_all();
        }
    };
    tokio::join!(kook_fut, oopz_fut);
}

async fn run_sync_tick(
    app: &AppHandle,
    rt: &ActivityRuntime,
    first_seen: &mut HashMap<String, i64>,
    mut snapshot: SystemSnapshot,
    stop_rx: &mut watch::Receiver<bool>,
) -> bool {
    let now = Instant::now();
    let (prefs, custom_games) = read_store_snapshot(rt);
    sanitize_snapshot_for_prefs(first_seen, prefs, &mut snapshot);
    let (oopz_ready, kook_had_catalog, cloud_custom_games) = {
        let sink = rt.kook.lock().await;
        let (kook_auth, oopz_ready) = platform_auth_snapshot(app);
        let auth_tok = match &kook_auth {
            KookAuthState::Ready { token, .. } | KookAuthState::Disconnected { token } => {
                Some(token.as_str())
            }
            KookAuthState::LoggedOut => None,
        };
        let had_cat = auth_tok.is_some_and(|t| sink.has_loaded_catalog_for(t));
        let cloud = if had_cat {
            sink.oopz_cloud_custom_rules(&custom_games)
        } else {
            Vec::new()
        };
        (oopz_ready, had_cat, cloud)
    };
    let mut kook_rx = rt.kook_gen.subscribe();
    let kook_start = *kook_rx.borrow_and_update();
    let mut oopz_rx = rt.oopz_gen.subscribe();
    let oopz_start = *oopz_rx.borrow_and_update();
    let sync_fut = async {
        let kook_fut = run_cancelable(&mut kook_rx, async {
            let mut sink = rt.kook.lock().await;
            sink.sync(app, prefs, &custom_games, &snapshot, now).await
        });
        let oopz_fut = run_cancelable(&mut oopz_rx, async {
            let mut sink = rt.oopz.lock().await;
            sink.sync(
                app,
                prefs,
                &custom_games,
                &cloud_custom_games,
                &snapshot,
                now,
            )
            .await
        });
        tokio::join!(kook_fut, oopz_fut)
    };
    let (kook_res, oopz_res) = tokio::select! {
        _ = stop_rx.changed() => return false,
        res = sync_fut => res,
    };
    apply_sync_status(
        &rt.status,
        &rt.active_game_processes,
        &snapshot,
        PlatformOutcome {
            gen_tx: &rt.kook_gen,
            start_gen: kook_start,
            result: kook_res,
        },
        PlatformOutcome {
            gen_tx: &rt.oopz_gen,
            start_gen: oopz_start,
            result: oopz_res,
        },
    );
    if oopz_ready {
        let sink = rt.kook.lock().await;
        let (after_kook_auth, after_oopz_ready) = platform_auth_snapshot(app);
        if after_oopz_ready {
            let after_tok = match &after_kook_auth {
                KookAuthState::Ready { token, .. } | KookAuthState::Disconnected { token } => {
                    Some(token.as_str())
                }
                KookAuthState::LoggedOut => None,
            };
            let after_cloud = if after_tok.is_some_and(|t| sink.has_loaded_catalog_for(t)) {
                sink.oopz_cloud_custom_rules(&custom_games)
            } else {
                Vec::new()
            };
            if (!kook_had_catalog && !after_cloud.is_empty())
                || (!cloud_custom_games.is_empty() && after_cloud.is_empty())
            {
                rt.wake.notify_one();
            }
        }
    }
    true
}

pub async fn run_loop(app: AppHandle, mut stop_rx: watch::Receiver<bool>) {
    let mut first_seen: HashMap<String, i64> = HashMap::new();
    let wake = app.state::<ActivityRuntime>().wake.clone();

    loop {
        if *stop_rx.borrow() {
            break;
        }
        let rt = app.state::<ActivityRuntime>();
        let (prefs, _) = read_store_snapshot(&rt);

        let (kook_auth, oopz_ready) = platform_auth_snapshot(&app);
        if matches!(kook_auth, KookAuthState::Ready { .. }) || oopz_ready {
            let Some(maybe_snapshot) = collect_or_skip(
                &mut first_seen,
                prefs,
                COLLECT_TIMEOUT,
                &mut stop_rx,
                collect_snapshot,
            )
            .await
            else {
                break;
            };
            if let Some(snapshot) = maybe_snapshot
                && !run_sync_tick(&app, &rt, &mut first_seen, snapshot, &mut stop_rx).await
            {
                break;
            }
        } else {
            first_seen.clear();
            tokio::select! {
                _ = stop_rx.changed() => break,
                () = reset_sinks_when_idle(&app) => {}
            }
            if let Ok(mut st) = rt.status.lock() {
                *st = ActivityStatus::default();
            }
            if let Ok(mut active) = rt.active_game_processes.lock() {
                *active = ActiveGameProcesses::default();
            }
        }

        tokio::select! {
            () = tokio::time::sleep(POLL_INTERVAL) => {}
            () = wake.notified() => {}
            _ = stop_rx.changed() => break,
        }
    }
}
