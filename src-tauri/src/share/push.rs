use serde::Serialize;
use tokio::sync::oneshot;

use super::bridge::{SourceKind, Vendor};
use super::loopback::Scope;
use super::signaling::{Tier, ViewerInfo};
use crate::error::AppResult;

mod driver;
mod recovery;
mod runner;
mod session;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_signaling;

#[cfg(test)]
pub(super) use self::recovery::LIVE_VENDOR_TEST_LOCK;
pub use self::recovery::live_vendor;
pub(super) use self::recovery::{Resumes, Voice, until_voice_ends};
pub use self::session::Session;

enum Control {
    Update(Tier, oneshot::Sender<AppResult<()>>),
    #[cfg(any(test, feature = "test-media"))]
    Renew(oneshot::Sender<AppResult<()>>),
}

#[derive(Debug, Clone)]
pub struct Request {
    pub channel_id: String,
    pub user_id: String,
    pub source_kind: SourceKind,
    pub source_id: u64,
    pub source_pid: u32,
    pub tier: Tier,
    pub audio: bool,
    pub vendor: Vendor,
}

impl Request {
    fn audio_scope(&self) -> Scope {
        match self.source_kind {
            SourceKind::Screen => Scope::Exclude(std::process::id()),
            SourceKind::Window => Scope::Include(self.source_pid),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ShareEvent {
    Live {
        width: u32,
        height: u32,
        watchable: bool,
    },
    Tier {
        resolution: u32,
        frame_rate: u32,
        width: u32,
        height: u32,
    },
    Stats {
        kbps: i32,
        fps: i32,
        width: i32,
        height: i32,
    },
    Viewers {
        viewers: Vec<ViewerInfo>,
        limit: Option<u32>,
    },
    Ended {
        message: Option<String>,
    },
}

pub type Sink = std::sync::Arc<dyn Fn(ShareEvent) + Send + Sync>;

pub type VoiceEnded = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>>;

pub type Rebuilt = tokio::sync::watch::Receiver<(u64, bool)>;
