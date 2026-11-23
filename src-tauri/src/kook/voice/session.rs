use super::{Api, Ctl, MicPrefs, Prefs, Sink, VoiceSession, attempt, mpsc, supervise};
use crate::platform::Platform;

#[must_use]
pub fn start(api: Api, channel_id: String, generation: u64, sink: Sink) -> VoiceSession {
    start_with(api, channel_id, generation, sink, MicPrefs::default())
}

#[must_use]
pub fn start_with(
    api: Api,
    channel_id: String,
    generation: u64,
    sink: Sink,
    mic: MicPrefs,
) -> VoiceSession {
    VoiceSession::spawn(
        Platform::Kook,
        channel_id.clone(),
        generation,
        sink,
        mic,
        move |ctl, sink, prefs| drive(api, channel_id, ctl, sink, prefs),
    )
}

async fn drive(
    api: Api,
    channel_id: String,
    ctl: mpsc::UnboundedReceiver<Ctl>,
    sink: Sink,
    prefs: Prefs,
) {
    let (s, p) = (sink.clone(), prefs.clone());
    let step = move |mut ctl: mpsc::UnboundedReceiver<Ctl>| {
        let (api, channel_id, sink, prefs) =
            (api.clone(), channel_id.clone(), s.clone(), p.clone());
        async move {
            let outcome = Box::pin(attempt(&api, &channel_id, &mut ctl, &sink, &prefs)).await;
            (outcome, ctl)
        }
    };
    supervise(ctl, &sink, &prefs, step).await;
}
