#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss
)]

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use wasmtime::{Engine, Module, Result};

pub mod asset;
#[cfg(test)]
pub mod real;
mod stage;
#[cfg(test)]
mod tests;
mod wasm;

pub use self::asset::sync;
pub use self::stage::Stage;
pub use self::wasm::Denoiser;

pub const BLOCK: usize = 128;

pub(super) static MODULE: OnceLock<(Engine, Module)> = OnceLock::new();
pub(super) static AUTHORIZED: AtomicBool = AtomicBool::new(false);
pub(super) static BROKEN: AtomicBool = AtomicBool::new(false);
#[cfg(test)]
pub(crate) static TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[must_use]
pub fn broken() -> bool {
    BROKEN.load(Ordering::SeqCst)
}

pub fn retry_agora() {
    BROKEN.store(false, Ordering::SeqCst);
}

pub fn set_authorized(on: bool) {
    AUTHORIZED.store(on, Ordering::SeqCst);
}

#[must_use]
pub fn is_authorized() -> bool {
    AUTHORIZED.load(Ordering::SeqCst)
}

#[allow(clippy::missing_errors_doc)]
pub fn prepare(wasm: &[u8]) -> Result<()> {
    if MODULE.get().is_some() {
        return Ok(());
    }
    let engine = Engine::default();
    let module = Module::new(&engine, wasm)?;
    let _ = MODULE.set((engine, module));
    Ok(())
}

#[must_use]
pub fn ready() -> bool {
    MODULE.get().is_some()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Rnnoise,
    #[default]
    #[serde(other)]
    Agora,
}

impl Mode {
    fn from_u8(v: u8) -> Self {
        if v == 1 { Self::Rnnoise } else { Self::Agora }
    }

    fn as_u8(self) -> u8 {
        match self {
            Self::Agora => 0,
            Self::Rnnoise => 1,
        }
    }
}

struct Inner {
    on: AtomicBool,
    mode: Arc<AtomicU8>,
    armed: AtomicBool,
    slot: Mutex<Option<Denoiser>>,
    on_fail: Arc<Mutex<Option<FailHook>>>,
}

pub type FailHook = Box<dyn Fn(String) + Send + Sync>;

#[derive(Clone)]
pub struct Denoise(Arc<Inner>);

impl Default for Denoise {
    fn default() -> Self {
        Self(Arc::new(Inner {
            on: AtomicBool::new(false),
            mode: Arc::new(AtomicU8::new(0)),
            armed: AtomicBool::new(false),
            slot: Mutex::new(None),
            on_fail: Arc::new(Mutex::new(None)),
        }))
    }
}

impl Denoise {
    #[must_use]
    pub fn child(&self) -> Self {
        Self(Arc::new(Inner {
            on: AtomicBool::new(true),
            mode: self.0.mode.clone(),
            armed: AtomicBool::new(false),
            slot: Mutex::new(None),
            on_fail: self.0.on_fail.clone(),
        }))
    }

    #[must_use]
    pub fn on(&self) -> bool {
        self.0.on.load(Ordering::Relaxed)
    }

    pub fn set(&self, on: bool) {
        self.0.on.store(on, Ordering::Relaxed);
    }

    pub fn on_fail(&self, hook: FailHook) {
        if let Ok(mut h) = self.0.on_fail.lock() {
            *h = Some(hook);
        }
    }

    #[must_use]
    pub fn mode(&self) -> Mode {
        Mode::from_u8(self.0.mode.load(Ordering::Relaxed))
    }

    pub fn set_mode(&self, mode: Mode) {
        self.0.mode.store(mode.as_u8(), Ordering::Relaxed);
    }

    pub(super) fn fail(&self, e: &wasmtime::Error) {
        if BROKEN.swap(true, Ordering::SeqCst) {
            return;
        }
        log::warn!("Agora 降噪故障，改用 RNNoise：{e:#}");
        if let Ok(h) = self.0.on_fail.lock()
            && let Some(h) = h.as_ref()
        {
            h(format!("{e:#}"));
        }
    }

    pub fn maintain(&self) {
        if !self.on()
            || self.mode() != Mode::Agora
            || broken()
            || self.0.armed.load(Ordering::SeqCst)
            || !ready()
            || !is_authorized()
        {
            return;
        }
        if self.0.slot.lock().is_ok_and(|s| s.is_some()) {
            return;
        }
        match Denoiser::new() {
            Ok(d) => {
                log::info!("Agora 降噪实例已就绪");
                if let Ok(mut s) = self.0.slot.lock() {
                    *s = Some(d);
                }
            }
            Err(e) => self.fail(&e),
        }
    }

    #[must_use]
    pub fn stage(&self) -> Stage {
        Stage::new(self.clone())
    }
}
