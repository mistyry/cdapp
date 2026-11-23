pub mod health;
pub mod peer;
pub mod sdp;
pub mod signal;

mod connect;
mod event;
mod mic;
mod outcome;
mod play;
mod room;
mod run;
mod session;
#[cfg(test)]
mod testing;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot};

use self::health::{DownStats, Health, UpStats};
use self::peer::{Leg, Media, MediaEvent, PcState, RemotePacket};
use self::sdp::{Consumer, JoinParams};
use self::signal::{DisconnectKind, Inbound, Signal};
use super::api::Api;
use crate::audio::capture::{AudioUplink, Capture, CaptureEvent};
use crate::audio::mic::{MicAction, MicCtl, MicStatus};
use crate::audio::mixer::{Mixer, Throttle};
use crate::audio::output::{OutputEvent, Playback};
use crate::error::{AppError, AppResult};

const HEALTH_TICK: Duration = Duration::from_secs(2);
const STATS_EVERY: Duration = Duration::from_secs(10);
const DEVICE_RETRY: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const MEDIA_CLOSE_TIMEOUT: Duration = Duration::from_secs(2);
const SPEAK_TICK: Duration = Duration::from_millis(100);
const SPEAK_EVERY: Duration = Duration::from_millis(200);
const REMOTE_QUEUE: usize = 256;

pub use self::event::{parse_peer, parse_peer_patch};
pub use self::session::{start, start_with};
pub use crate::voice::{
    EndReason, MAX_REBUILDS, MicPrefs, Peer, PeerPatch, Phase, Sink, VoiceControl, VoiceEnded,
    VoiceEvent, VoiceSession,
};
#[cfg(any(test, feature = "test-media"))]
pub use crate::voice::{Fault, Tap};

use self::connect::{Live, Slots, attempt};
use self::event::id_of;
use self::mic::{MicRun, ProducerDone, own_say, producer_queue};
use self::outcome::{closed_outcome, failed_join, settle_lost};
use self::play::{Play, headset_queue, new_mixer};
use self::room::{LinkMeter, Room};
use self::run::run;
#[cfg(test)]
use crate::voice::LEAVE_TIMEOUT;
use crate::voice::{
    Ctl, Lost, Outcome, Prefs, deafen_prefs, lost, mute_prefs, offline_ctl, output_event,
    prefs_get, supervise,
};
