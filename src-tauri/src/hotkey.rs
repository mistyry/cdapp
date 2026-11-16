use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use handy_keys::KeyboardListener;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::error::{AppError, AppResult};

mod config;
mod keys;
mod matcher;
mod plan;
mod watchdog;

use config::Bindings;
use keys::Combo;
use matcher::{Input, Matcher};
pub(crate) use plan::Entry;
use plan::Status;
use watchdog::{Poller, Watchdog};

const STATUS_EVENT: &str = "hotkey://status";
const TRIGGER_EVENT: &str = "hotkey://trigger";
const MAIN: &str = "main";
const POLL: Duration = Duration::from_millis(20);
const START_WAIT: Duration = Duration::from_secs(3);
pub(crate) const FORWARDED: [&str; 2] = ["mic.toggle", "headset.toggle"];
pub(crate) const HELD: [&str; 1] = ["voice.ptt"];

type Handler<R> = Arc<dyn Fn(&AppHandle<R>, &str, bool) + Send + Sync>;

#[derive(Clone, serde::Serialize)]
struct Trigger<'a> {
    action: &'a str,
    down: bool,
}

pub(crate) struct Handlers<R: Runtime> {
    routes: Vec<(String, Handler<R>)>,
}

impl<R: Runtime> Default for Handlers<R> {
    fn default() -> Self {
        Self { routes: Vec::new() }
    }
}

impl<R: Runtime> Handlers<R> {
    pub(crate) fn on(
        &mut self,
        pattern: &str,
        f: impl Fn(&AppHandle<R>, &str, bool) + Send + Sync + 'static,
    ) {
        self.routes.push((pattern.to_owned(), Arc::new(f)));
    }

    fn find(&self, action: &str) -> Option<Handler<R>> {
        self.routes
            .iter()
            .filter(|(p, _)| matches(p, action))
            .max_by_key(|(p, _)| p.len())
            .map(|(_, h)| h.clone())
    }

    fn handles(&self, action: &str) -> bool {
        self.routes.iter().any(|(p, _)| matches(p, action))
    }
}

fn matches(pattern: &str, action: &str) -> bool {
    pattern == action || pattern.ends_with('.') && action.starts_with(pattern)
}

#[derive(Default)]
struct Inner {
    bindings: Bindings,
    entries: Vec<Entry>,
    active: HashMap<Combo, String>,
    held: std::collections::BTreeSet<String>,
    suspended: bool,
    token: Option<u64>,
    unavailable: Option<String>,
}

impl Inner {
    fn route(&mut self, combo: Combo, down: bool) -> Option<String> {
        if !down {
            let action = self.active.get(&combo)?;
            return self.held.remove(action).then(|| action.clone());
        }
        if self.suspended {
            return None;
        }
        let action = self.active.get(&combo)?.clone();
        if !self.held.insert(action.clone()) {
            return None;
        }
        Some(action)
    }

    fn near_miss(&self, combo: Combo) -> bool {
        !self.suspended
            && !self.active.contains_key(&combo)
            && self.active.keys().any(|c| c.key == combo.key)
    }

    fn drop_held(&mut self) -> Vec<String> {
        std::mem::take(&mut self.held).into_iter().collect()
    }

    fn suspend(&mut self, on: bool, token: u64) -> bool {
        if on {
            let changed = !self.suspended || self.token != Some(token);
            self.suspended = true;
            self.token = Some(token);
            return changed;
        }
        if !self.suspended || self.token != Some(token) {
            return false;
        }
        self.suspended = false;
        self.token = None;
        true
    }

    fn resume(&mut self) {
        self.suspended = false;
        self.token = None;
    }
}

fn edit(
    bindings: &Bindings,
    action: &str,
    keys: Option<&str>,
    routed: impl Fn(&str) -> bool,
) -> AppResult<Bindings> {
    if !config::valid_action(action) {
        return Err(AppError::Other("动作无效".into()));
    }
    let mut next = bindings.clone();
    match keys.map(str::trim).filter(|k| !k.is_empty()) {
        Some(k) => {
            if !routed(action) {
                return Err(AppError::Other("该动作暂不支持快捷键".into()));
            }
            let k = plan::canonical(k).ok_or_else(|| AppError::Other("组合键无效".into()))?;
            next.insert(action.to_owned(), k);
        }
        None => {
            next.remove(action);
        }
    }
    Ok(next)
}

struct Worker {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<()>,
}

pub(crate) struct Hotkeys<R: Runtime> {
    inner: Mutex<Inner>,
    serial: Mutex<()>,
    worker: Mutex<Option<Worker>>,
    handlers: Handlers<R>,
}

impl<R: Runtime> Hotkeys<R> {
    fn new(handlers: Handlers<R>) -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
            serial: Mutex::new(()),
            worker: Mutex::new(None),
            handlers,
        }
    }

    fn lock(&self) -> AppResult<MutexGuard<'_, Inner>> {
        self.inner
            .lock()
            .map_err(|_| AppError::Other("快捷键状态锁损坏".into()))
    }

    fn serial(&self) -> AppResult<MutexGuard<'_, ()>> {
        self.serial
            .lock()
            .map_err(|_| AppError::Other("快捷键状态锁损坏".into()))
    }

    pub(crate) fn entries(&self) -> AppResult<Vec<Entry>> {
        Ok(self.lock()?.entries.clone())
    }

    pub(crate) fn held(&self, action: &str) -> bool {
        self.inner.lock().is_ok_and(|g| g.held.contains(action))
    }

    fn route(&self, combo: Combo, down: bool) -> Option<String> {
        self.inner.lock().ok()?.route(combo, down)
    }

    fn release_all(&self, app: &AppHandle<R>) {
        let held = self
            .inner
            .lock()
            .map(|mut g| g.drop_held())
            .unwrap_or_default();
        for action in held {
            if let Some(h) = self.handlers.find(&action) {
                h(app, &action, false);
            }
        }
    }

    fn set_unavailable(&self, reason: Option<String>) {
        if let Ok(mut g) = self.inner.lock() {
            g.unavailable = reason;
        }
    }
}

fn dispatch<R: Runtime>(app: &AppHandle<R>, combo: Combo, down: bool) {
    let Some(hk) = app.try_state::<Hotkeys<R>>() else {
        return;
    };
    let Some(action) = hk.route(combo, down) else {
        if down && hk.inner.lock().is_ok_and(|g| g.near_miss(combo)) {
            log::info!("已绑定按键因修饰键不符未触发：当前修饰键 {}", combo.mods);
        }
        return;
    };
    log::debug!(
        "快捷键触发：{action} {}",
        if down { "按下" } else { "松开" }
    );
    match hk.handlers.find(&action) {
        Some(h) => h(app, &action, down),
        None => log::debug!("快捷键动作无处理：{action}"),
    }
}

fn listen<R: Runtime>(app: &AppHandle<R>, stop: &AtomicBool, ready: &mpsc::Sender<AppResult<()>>) {
    let listener = match KeyboardListener::new() {
        Ok(l) => l,
        Err(e) => {
            let _ = ready.send(Err(AppError::Other(e.to_string())));
            return;
        }
    };
    let _ = ready.send(Ok(()));
    log::info!("快捷键监听启动，绑定 {} 个", config::load().len());
    let mut matcher = Matcher::default();
    let mut dog = Watchdog::default();
    let mut poller = Poller::default();
    let mut seen = false;
    while !stop.load(Ordering::SeqCst) {
        match listener.recv_timeout(POLL) {
            Ok(e) => {
                dog.heard();
                if !seen {
                    seen = true;
                    log::info!("快捷键监听已收到按键事件");
                }
                if let (Some(key), true) = (e.key, e.is_key_down) {
                    poller.heard(key, Instant::now());
                }
                for (combo, down) in matcher.feed(Input::from_event(&e)) {
                    dispatch(app, combo, down);
                }
            }
            Err(handy_keys::Error::Timeout) => {}
            Err(e) => {
                log::warn!("快捷键监听中断：{e}");
                lost(app, e.to_string());
                return;
            }
        }
        let now = Instant::now();
        let sample = watchdog::physical_sample();
        if dog.poll(now, sample.seen()) {
            log::warn!("快捷键钩子未收到按键事件，已改用按键状态轮询补位");
        }
        let bound = bound_combos(app);
        for (combo, down) in poller.feed(&bound, watchdog::physical_mods(), &sample, now) {
            dispatch(app, combo, down);
        }
    }
    log::info!("快捷键监听停止，绑定 {} 个", config::load().len());
}

fn bound_combos<R: Runtime>(app: &AppHandle<R>) -> Vec<Combo> {
    app.try_state::<Hotkeys<R>>()
        .and_then(|hk| {
            hk.inner
                .lock()
                .ok()
                .map(|g| g.active.keys().copied().collect())
        })
        .unwrap_or_default()
}

fn lost<R: Runtime>(app: &AppHandle<R>, reason: String) {
    let Some(hk) = app.try_state::<Hotkeys<R>>() else {
        return;
    };
    hk.set_unavailable(Some(reason));
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let hk = app.state::<Hotkeys<R>>();
        let Ok(_serial) = hk.serial() else {
            return;
        };
        let bindings = hk.lock().map(|g| g.bindings.clone()).unwrap_or_default();
        if let Err(e) = apply_locked(&app, &hk, &bindings) {
            log::warn!("快捷键状态刷新失败：{e}");
        }
    });
}

fn ensure_listening<R: Runtime>(app: &AppHandle<R>, hk: &Hotkeys<R>) {
    let Ok(mut slot) = hk.worker.lock() else {
        return;
    };
    if slot.as_ref().is_some_and(|w| !w.handle.is_finished()) {
        return;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = mpsc::channel();
    let thread_app = app.clone();
    let thread_stop = stop.clone();
    let spawned = std::thread::Builder::new()
        .name("hotkey-listen".into())
        .spawn(move || listen(&thread_app, &thread_stop, &tx));
    let handle = match spawned {
        Ok(h) => h,
        Err(e) => {
            hk.set_unavailable(Some(e.to_string()));
            return;
        }
    };
    let result = rx
        .recv_timeout(START_WAIT)
        .unwrap_or_else(|_| Err(AppError::Other("监听未启动".into())));
    match result {
        Ok(()) => hk.set_unavailable(None),
        Err(e) => {
            log::warn!("快捷键监听启动失败：{e}");
            hk.set_unavailable(Some(e.to_string()));
        }
    }
    *slot = Some(Worker { stop, handle });
}

pub(crate) fn shutdown<R: Runtime>(app: &AppHandle<R>) {
    let Some(hk) = app.try_state::<Hotkeys<R>>() else {
        return;
    };
    let worker = hk.worker.lock().ok().and_then(|mut w| w.take());
    if let Some(w) = worker {
        w.stop.store(true, Ordering::SeqCst);
        let _ = w.handle.join();
    }
}

fn emit_trigger<R: Runtime>(app: &AppHandle<R>, action: &str, down: bool) {
    if let Err(e) = app.emit_to(MAIN, TRIGGER_EVENT, Trigger { action, down }) {
        log::warn!("事件广播失败：{e}");
    }
}

pub(crate) fn forward<R: Runtime>(app: &AppHandle<R>, action: &str, down: bool) {
    if down {
        emit_trigger(app, action, true);
    }
}

pub(crate) fn forward_held<R: Runtime>(app: &AppHandle<R>, action: &str, down: bool) {
    emit_trigger(app, action, down);
}

pub(crate) fn init<R: Runtime>(app: &AppHandle<R>, handlers: Handlers<R>) {
    app.manage(Hotkeys::new(handlers));
    if let Err(e) = reload(app) {
        log::warn!("快捷键加载失败：{e}");
    }
}

pub(crate) fn on_page_load<R: Runtime>(app: &AppHandle<R>) {
    if app.try_state::<Hotkeys<R>>().is_none() {
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(e) = reload(&app) {
            log::warn!("快捷键复位失败：{e}");
        }
    });
}

fn apply_locked<R: Runtime>(
    app: &AppHandle<R>,
    hk: &Hotkeys<R>,
    bindings: &Bindings,
) -> AppResult<Vec<Entry>> {
    hk.release_all(app);
    let (suspended, unavailable) = {
        let mut g = hk.lock()?;
        g.active.clear();
        g.bindings.clone_from(bindings);
        (g.suspended, g.unavailable.clone())
    };
    let (entries, active) = sync(&hk.handlers, bindings, suspended, unavailable.as_deref());
    {
        let mut g = hk.lock()?;
        g.entries.clone_from(&entries);
        g.active = active;
    }
    if let Err(e) = app.emit_to(MAIN, STATUS_EVENT, &entries) {
        log::warn!("事件广播失败：{e}");
    }
    Ok(entries)
}

fn sync<R: Runtime>(
    handlers: &Handlers<R>,
    bindings: &Bindings,
    suspended: bool,
    unavailable: Option<&str>,
) -> (Vec<Entry>, HashMap<Combo, String>) {
    let known: Bindings = bindings
        .iter()
        .filter(|(a, _)| handlers.handles(a))
        .map(|(a, k)| (a.clone(), k.clone()))
        .collect();
    let mut active = HashMap::new();
    let mut entries = Vec::new();
    for (mut entry, combo) in plan::plan(&known) {
        if let Some(c) = combo {
            if let Some(reason) = unavailable {
                entry.status = Status::Failed {
                    message: reason.to_owned(),
                };
            } else if suspended {
                entry.status = Status::Suspended;
            } else {
                active.insert(c, entry.action.clone());
            }
        }
        entries.push(entry);
    }
    (entries, active)
}

pub(crate) fn bind<R: Runtime>(
    app: &AppHandle<R>,
    action: &str,
    keys: Option<&str>,
) -> AppResult<Vec<Entry>> {
    let hk = app.state::<Hotkeys<R>>();
    let _serial = hk.serial()?;
    let next = edit(&hk.lock()?.bindings, action, keys, |a| {
        hk.handlers.handles(a)
    })?;
    config::save(&next)?;
    apply_locked(app, &hk, &next)
}

pub(crate) fn reload<R: Runtime>(app: &AppHandle<R>) -> AppResult<Vec<Entry>> {
    let hk = app.state::<Hotkeys<R>>();
    let _serial = hk.serial()?;
    hk.lock()?.resume();
    ensure_listening(app, &hk);
    apply_locked(app, &hk, &config::load())
}

pub(crate) fn suspend<R: Runtime>(
    app: &AppHandle<R>,
    on: bool,
    token: u64,
) -> AppResult<Vec<Entry>> {
    let hk = app.state::<Hotkeys<R>>();
    let _serial = hk.serial()?;
    let bindings = {
        let mut g = hk.lock()?;
        if !g.suspend(on, token) {
            return Ok(g.entries.clone());
        }
        g.bindings.clone()
    };
    apply_locked(app, &hk, &bindings)
}

#[cfg(test)]
mod tests {
    use super::keys::Mods;
    use super::{Bindings, Combo, FORWARDED, HELD, Inner, config, edit, matches};
    use handy_keys::Key;

    #[test]
    fn forwards_voice_toggles() {
        for a in ["mic.toggle", "headset.toggle"] {
            assert!(FORWARDED.contains(&a));
            assert!(config::valid_action(a));
            assert_eq!(FORWARDED.iter().filter(|p| matches(p, a)).count(), 1);
        }
        assert!(HELD.contains(&"voice.ptt"));
        assert!(config::valid_action("voice.ptt"));
        assert!(!FORWARDED.iter().any(|p| matches(p, "voice.ptt")));
    }

    const PTT: Combo = Combo {
        mods: Mods::CONTROL,
        key: Key::Space,
    };
    const MIC: Combo = Combo {
        mods: Mods::SHIFT,
        key: Key::M,
    };
    const NONE: Combo = Combo {
        mods: Mods::ALT,
        key: Key::Q,
    };

    fn bound() -> Inner {
        let mut s = Inner::default();
        s.active.insert(PTT, "voice.ptt".into());
        s.active.insert(MIC, "mic.toggle".into());
        s
    }

    #[test]
    fn routes_press_then_release_once() {
        let mut s = bound();
        assert_eq!(s.route(PTT, true).as_deref(), Some("voice.ptt"));
        assert_eq!(s.route(PTT, true), None);
        assert_eq!(s.route(PTT, false).as_deref(), Some("voice.ptt"));
        assert_eq!(s.route(PTT, false), None);
        assert_eq!(s.route(NONE, true), None);
    }

    #[test]
    fn suspended_blocks_press_but_not_release() {
        let mut s = bound();
        assert_eq!(s.route(PTT, true).as_deref(), Some("voice.ptt"));
        s.suspend(true, 1);
        assert_eq!(s.route(MIC, true), None);
        assert_eq!(s.route(PTT, false).as_deref(), Some("voice.ptt"));
        assert_eq!(s.route(MIC, false), None);
    }

    #[test]
    fn drop_held_forgets_pending_release() {
        let mut s = bound();
        s.route(PTT, true);
        s.route(MIC, true);
        let mut held = s.drop_held();
        held.sort();
        assert_eq!(held, ["mic.toggle", "voice.ptt"]);
        assert_eq!(s.route(PTT, false), None);
        assert_eq!(s.drop_held(), Vec::<String>::new());
    }

    #[test]
    fn routes_exact_and_prefix() {
        assert!(matches("mic.toggle", "mic.toggle"));
        assert!(matches("soundpad.", "soundpad.42.play"));
        assert!(!matches("mic.toggle", "mic.toggle2"));
        assert!(!matches("soundpad.", "soundpad"));
        assert!(!matches("mic.", "other"));
    }

    #[test]
    fn stale_token_does_not_resume() {
        let mut s = Inner::default();
        assert!(s.suspend(true, 1));
        assert!(s.suspend(true, 2));
        assert!(!s.suspend(false, 1));
        assert!(s.suspended);
        assert!(s.suspend(false, 2));
        assert!(!s.suspended);
        assert!(!s.suspend(false, 2));
    }

    #[test]
    fn resume_clears_token() {
        let mut s = Inner::default();
        s.suspend(true, 5);
        s.resume();
        assert!(!s.suspended);
        assert!(s.token.is_none());
        assert!(!s.suspend(false, 5));
    }

    #[test]
    fn binds_accumulate_while_suspended() {
        let any = |_: &str| true;
        let mut s = Inner::default();
        s.suspend(true, 1);
        s.bindings = edit(&s.bindings, "mic.toggle", Some("ctrl+m"), any).unwrap();
        s.bindings = edit(&s.bindings, "soundpad.a.play", Some("F5"), any).unwrap();
        assert!(s.suspended);
        assert_eq!(s.bindings.len(), 2);
        assert_eq!(s.bindings["mic.toggle"], "control+KeyM");
        s.bindings = edit(&s.bindings, "mic.toggle", None, any).unwrap();
        assert_eq!(s.bindings.len(), 1);
        assert!(edit(&Bindings::new(), "bad id", Some("F1"), any).is_err());
        assert!(edit(&Bindings::new(), "a", Some("ctrl+"), any).is_err());
    }

    #[test]
    fn single_key_binding_is_allowed() {
        let any = |_: &str| true;
        let b = edit(&Bindings::new(), "mic.toggle", Some("KeyJ"), any).unwrap();
        assert_eq!(b["mic.toggle"], "KeyJ");
    }

    #[test]
    fn near_miss_only_for_bound_key_with_other_mods() {
        let mut s = bound();
        let alt_space = Combo {
            mods: Mods::ALT,
            key: Key::Space,
        };
        assert!(s.near_miss(alt_space));
        assert!(!s.near_miss(PTT));
        assert!(!s.near_miss(NONE));
        s.suspend(true, 1);
        assert!(!s.near_miss(alt_space));
    }

    #[test]
    fn unrouted_action_only_allows_clearing() {
        let none = |_: &str| false;
        let mut b = Bindings::new();
        b.insert("old.gone".into(), "F3".into());
        let e = edit(&b, "old.gone", Some("F4"), none).unwrap_err();
        assert_eq!(e.to_string(), "该动作暂不支持快捷键");
        let cleared = edit(&b, "old.gone", None, none).unwrap();
        assert!(cleared.is_empty());
        assert!(edit(&b, "old.gone", Some("  "), none).unwrap().is_empty());
    }
}
