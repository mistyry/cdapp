use std::time::Duration;

use tokio::sync::oneshot;

use super::super::bridge::Vendor;
use super::{Rebuilt, VoiceEnded};
use crate::error::{AppError, AppResult};

pub(super) const MAX_RESUMES: u32 = 3;
const RESUME_STABLE: Duration = Duration::from_secs(60);
pub(super) const REBUILD_GRACE: Duration = Duration::from_secs(5);

pub(in crate::share) type Voice = futures_util::future::Fuse<VoiceEnded>;

static LIVE_VENDOR: std::sync::Mutex<(u64, Option<Vendor>)> = std::sync::Mutex::new((0, None));
#[cfg(test)]
pub(in crate::share) static LIVE_VENDOR_TEST_LOCK: tokio::sync::Mutex<()> =
    tokio::sync::Mutex::const_new(());

pub(super) fn set_live_vendor(v: Option<Vendor>) -> u64 {
    if let Ok(mut g) = LIVE_VENDOR.lock() {
        g.0 = g.0.wrapping_add(1);
        g.1 = v;
        return g.0;
    }
    0
}

pub(super) fn clear_live_vendor(owner: u64) {
    if let Ok(mut g) = LIVE_VENDOR.lock()
        && g.0 == owner
    {
        g.1 = None;
    }
}

#[must_use]
pub fn live_vendor() -> Option<Vendor> {
    LIVE_VENDOR.lock().ok().and_then(|g| g.1)
}

fn voice_gone() -> AppError {
    AppError::Other("已退出语音频道".into())
}

async fn during_rebuild(rebuilt: &mut Rebuilt, seen: u64) -> bool {
    tokio::time::timeout(
        REBUILD_GRACE,
        rebuilt.wait_for(|&(count, rebuilding)| rebuilding || count != seen),
    )
    .await
    .is_ok_and(|r| r.is_ok())
}

async fn voice_back(
    rebuilt: &mut Rebuilt,
    voice: &mut Voice,
    stop: &mut oneshot::Receiver<()>,
) -> AppResult<Option<u64>> {
    tokio::select! {
        _ = stop => Ok(None),
        () = voice => Err(voice_gone()),
        r = rebuilt.wait_for(|s| !s.1) => match r {
            Ok(s) => Ok(Some(s.0)),
            Err(_) => Err(voice_gone()),
        },
    }
}

pub(in crate::share) struct Resumes {
    pub(super) seen: u64,
    pub(super) count: u32,
    since: tokio::time::Instant,
}

impl Resumes {
    pub(in crate::share) fn new(rebuilt: &mut Rebuilt) -> Self {
        Self {
            seen: rebuilt.borrow_and_update().0,
            count: 0,
            since: tokio::time::Instant::now(),
        }
    }

    pub(in crate::share) fn sync(&mut self, rebuilt: &mut Rebuilt) {
        let (count, rebuilding) = *rebuilt.borrow_and_update();
        if !rebuilding {
            self.seen = count;
        }
    }

    pub(in crate::share) async fn recover(
        &mut self,
        e: AppError,
        rebuilt: &mut Rebuilt,
        voice: &mut Voice,
        stop: &mut oneshot::Receiver<()>,
        notify: impl FnOnce(&AppError, u32),
    ) -> AppResult<bool> {
        use futures_util::future::FusedFuture;
        if voice.is_terminated() {
            return Err(voice_gone());
        }
        let rebuilding = tokio::select! {
            _ = &mut *stop => return Ok(false),
            () = &mut *voice => return Err(voice_gone()),
            r = during_rebuild(rebuilt, self.seen) => r,
        };
        if !rebuilding {
            return Err(e);
        }
        if self.since.elapsed() >= RESUME_STABLE {
            self.count = 0;
        }
        if self.count >= MAX_RESUMES {
            return Err(e);
        }
        self.count += 1;
        notify(&e, self.count);
        let Some(n) = voice_back(rebuilt, voice, stop).await? else {
            return Ok(false);
        };
        self.seen = n;
        self.since = tokio::time::Instant::now();
        Ok(true)
    }
}

pub(in crate::share) async fn until_voice_ends<T>(
    voice: &mut Voice,
    fut: impl std::future::Future<Output = AppResult<T>>,
) -> AppResult<T> {
    tokio::select! {
        r = fut => r,
        () = voice => Err(voice_gone()),
    }
}
