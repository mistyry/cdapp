#[cfg(windows)]
mod connect;
#[cfg(any(windows, test))]
mod ctl;
#[cfg(any(windows, test))]
mod health;
#[cfg(any(windows, test))]
mod lane;
#[cfg(any(windows, test))]
mod mic;
#[cfg(any(windows, test))]
mod pcm;
#[cfg(any(windows, test))]
mod protocol;
#[cfg(windows)]
mod session;
#[cfg(windows)]
mod session_ctl;
#[cfg(windows)]
mod session_events;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_lifecycle;

#[cfg(windows)]
use self::connect::drive;
use super::api::OopzApi;
use super::cache::OopzCache;
use crate::platform::Platform;
use crate::voice::{MicPrefs, Sink, VoiceSession};

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone)]
pub(crate) struct OopzVoiceContext {
    pub(crate) api: OopzApi,
    pub(crate) cache: OopzCache,
    pub(crate) area_id: String,
    pub(crate) channel_id: String,
    pub(crate) self_uid: String,
    pub(crate) self_pid: String,
    pub(crate) self_name: String,
    pub(crate) self_avatar: String,
}

#[must_use]
pub(crate) fn start_with(
    ctx: OopzVoiceContext,
    generation: u64,
    sink: Sink,
    mic: MicPrefs,
) -> VoiceSession {
    let channel_id = ctx.channel_id.clone();
    VoiceSession::spawn(
        Platform::Oopz,
        channel_id,
        generation,
        sink,
        mic,
        move |ctl, sink, prefs| drive(ctx, ctl, sink, prefs),
    )
}

#[cfg(not(windows))]
async fn drive(
    _ctx: OopzVoiceContext,
    ctl: tokio::sync::mpsc::UnboundedReceiver<crate::voice::Ctl>,
    sink: Sink,
    _prefs: crate::voice::Prefs,
) {
    drop(ctl);
    sink(crate::voice::VoiceEvent::state(
        crate::voice::Phase::Disconnected,
        Some(crate::voice::EndReason::JoinFailed),
        Some("当前系统暂不支持 OOPZ 语音频道".into()),
    ));
}
