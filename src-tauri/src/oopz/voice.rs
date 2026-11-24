#[cfg(any(windows, test))]
use std::collections::VecDeque;
#[cfg(any(windows, test))]
use std::sync::{Arc, Mutex};
#[cfg(any(windows, test))]
use std::time::{Duration, Instant, SystemTime};

#[cfg(any(windows, test))]
use serde::Deserialize;
#[cfg(any(windows, test))]
use tokio::sync::{mpsc, oneshot};

use super::api::OopzApi;
use super::cache::OopzCache;
#[cfg(any(windows, test))]
use crate::audio::mic::{MicAction, MicCtl, MicStatus};
use crate::platform::Platform;
#[cfg(any(windows, test))]
use crate::voice::health::{Checked, Health, Problem};
#[cfg(any(windows, test))]
use crate::voice::{Ctl, EndReason, Lost, Outcome, Prefs, health, offline_ctl};
use crate::voice::{MicPrefs, Sink, VoiceSession};

#[cfg(any(windows, test))]
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct DataStreamState {
    #[serde(default)]
    pub(crate) uid: String,
    #[serde(default)]
    pub(crate) cid: Option<u64>,
    #[serde(default)]
    pub(crate) m: Option<i32>,
    #[serde(default)]
    pub(crate) hm: Option<i32>,
}

#[cfg(any(windows, test))]
#[must_use]
pub(crate) fn parse_data_stream_msg(bytes: &[u8]) -> Option<DataStreamState> {
    let parsed: DataStreamState = serde_json::from_slice(bytes).ok()?;
    if parsed.uid.is_empty() && parsed.cid.is_none() {
        return None;
    }
    Some(parsed)
}

#[cfg(any(windows, test))]
#[must_use]
pub(crate) fn encode_data_stream_msg(
    uid: &str,
    pid_num: u64,
    muted: bool,
    deafened: bool,
) -> Vec<u8> {
    serde_json::json!({
        "m": i32::from(muted),
        "uid": uid,
        "cid": pid_num,
        "hm": i32::from(deafened)
    })
    .to_string()
    .into_bytes()
}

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

#[cfg(any(windows, test))]
fn to_mono_i16(samples: &[i16], channels: u16) -> Vec<i16> {
    if channels <= 1 {
        return samples.to_vec();
    }
    let ch = usize::from(channels);
    samples
        .chunks_exact(ch)
        .map(|frame| {
            let sum: i32 = frame.iter().map(|&s| i32::from(s)).sum();
            i16::try_from(sum / i32::from(channels)).unwrap_or(0)
        })
        .collect()
}

#[cfg(any(windows, test))]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
fn resample_mono_to_48k(samples: &[i16], rate: u32) -> Vec<i16> {
    if samples.is_empty() || rate == 0 || rate == crate::audio::dsp::RATE {
        return samples.to_vec();
    }
    let target = u128::from(crate::audio::dsp::RATE);
    let src_rate = u128::from(rate);
    let out_len_u128 = ((samples.len() as u128 * target + src_rate / 2) / src_rate).max(1);
    let out_len = usize::try_from(out_len_u128).unwrap_or(usize::MAX);
    if samples.len() == 1 {
        return vec![samples[0]; out_len];
    }
    let max_idx = samples.len() - 1;
    let step = f64::from(rate) / f64::from(crate::audio::dsp::RATE);
    (0..out_len)
        .map(|i| {
            let pos = (i as f64) * step;
            let idx0 = (pos.floor() as usize).min(max_idx);
            let idx1 = (idx0 + 1).min(max_idx);
            let frac = pos - idx0 as f64;
            let a = f64::from(samples[idx0]);
            let b = f64::from(samples[idx1]);
            let val = a + (b - a) * frac;
            val.round().clamp(f64::from(i16::MIN), f64::from(i16::MAX)) as i16
        })
        .collect()
}

#[cfg(any(windows, test))]
fn normalize_downlink_pcm(
    samples: &[i16],
    rate: u32,
    channels: u16,
) -> std::borrow::Cow<'_, [i16]> {
    let mono = if channels <= 1 {
        std::borrow::Cow::Borrowed(samples)
    } else {
        std::borrow::Cow::Owned(to_mono_i16(samples, channels))
    };
    if rate == 0 || rate == crate::audio::dsp::RATE || mono.is_empty() {
        return mono;
    }
    std::borrow::Cow::Owned(resample_mono_to_48k(&mono, rate))
}

#[cfg(any(windows, test))]
const DEVICE_RETRY: Duration = Duration::from_secs(10);

#[cfg(any(windows, test))]
fn mic_retry_due(
    mic_ctl: &mut MicCtl,
    failed_at: &mut Option<Instant>,
    server_disabled: bool,
    now: Instant,
) -> Option<Vec<MicAction>> {
    let due = failed_at.is_some_and(|t| now.saturating_duration_since(t) >= DEVICE_RETRY);
    if !due {
        return None;
    }
    *failed_at = None;
    (!mic_ctl.muted() && !mic_ctl.running() && !server_disabled).then(|| mic_ctl.set_muted(false))
}

#[cfg(any(windows, test))]
trait MicHooks {
    fn start_capture(&mut self);
    fn stop_capture(&mut self) -> impl std::future::Future<Output = ()>;
    fn set_mic_mute(&mut self, muted: bool) -> Result<(), String>;
    fn report(&mut self, status: MicStatus, muted: bool, message: Option<String>);
}

#[cfg(any(windows, test))]
async fn drive_mic_actions<H: MicHooks>(
    actions: Vec<MicAction>,
    mic_ctl: &mut MicCtl,
    server_disabled: bool,
    hooks: &mut H,
) -> (Option<String>, bool) {
    let mut queue = VecDeque::from(actions);
    let mut first_err = None;
    let mut synced_mute = false;
    while let Some(a) = queue.pop_front() {
        match a {
            MicAction::Start => {
                hooks.stop_capture().await;
                hooks.start_capture();
            }
            MicAction::Stop => {
                hooks.stop_capture().await;
            }
            MicAction::Pause | MicAction::Resume => {
                let pause = a == MicAction::Pause;
                let mute = pause || server_disabled;
                let res = hooks.set_mic_mute(mute);
                synced_mute = true;
                if let Err(e) = &res
                    && first_err.is_none()
                {
                    first_err = Some(e.clone());
                }
                let next = mic_ctl.on_producer(pause, res);
                log::info!(
                    "OOPZ MicCtl::on_producer pause={pause} server_disabled={server_disabled} muted={} running={} next={next:?}",
                    mic_ctl.muted(),
                    mic_ctl.running()
                );
                queue.extend(next);
            }
            MicAction::Report(status, message) => {
                hooks.report(status, mic_ctl.muted(), message);
            }
        }
    }
    (first_err, synced_mute)
}

#[cfg(any(windows, test))]
async fn await_with_offline_ctl<F: std::future::Future>(
    fut: F,
    ctl: &mut tokio::sync::mpsc::UnboundedReceiver<Ctl>,
    sink: &Sink,
    prefs: &Prefs,
) -> Option<F::Output> {
    tokio::pin!(fut);
    loop {
        tokio::select! {
            biased;
            c = ctl.recv() => match c {
                Some(Ctl::Leave) | None => return None,
                Some(c) => offline_ctl(c, sink, prefs),
            },
            res = &mut fut => return Some(res),
        }
    }
}

#[cfg(any(windows, test))]
fn drain_offline_ctl(
    ctl: &mut tokio::sync::mpsc::UnboundedReceiver<Ctl>,
    sink: &Sink,
    prefs: &Prefs,
) -> bool {
    loop {
        match ctl.try_recv() {
            Ok(Ctl::Leave) | Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                return false;
            }
            Ok(c) => offline_ctl(c, sink, prefs),
            Err(tokio::sync::mpsc::error::TryRecvError::Empty) => return true,
        }
    }
}

#[cfg(any(windows, test))]
#[derive(Debug, Clone, PartialEq, Eq)]
enum JoinWait {
    Ready,
    Left,
    Lost(String),
    Failed(String),
}

#[cfg(any(windows, test))]
async fn wait_for_join<E>(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<E>,
    timeout: Duration,
    ctl: &mut tokio::sync::mpsc::UnboundedReceiver<Ctl>,
    sink: &Sink,
    prefs: &Prefs,
    classify: impl Fn(E) -> Option<JoinWait>,
) -> JoinWait {
    let wait_fut = async {
        let deadline = tokio::time::sleep(timeout);
        tokio::pin!(deadline);
        loop {
            tokio::select! {
                biased;
                ev = rx.recv() => match ev {
                    Some(e) => if let Some(res) = classify(e) {
                        return res;
                    }
                    None => return JoinWait::Lost("Agora 事件通道中断".into()),
                },
                () = &mut deadline => return JoinWait::Lost("加入 Agora 语音频道超时".into()),
            }
        }
    };
    match await_with_offline_ctl(wait_fut, ctl, sink, prefs).await {
        Some(JoinWait::Ready) => {
            if drain_offline_ctl(ctl, sink, prefs) {
                JoinWait::Ready
            } else {
                JoinWait::Left
            }
        }
        Some(other) => other,
        None => JoinWait::Left,
    }
}

#[cfg(any(windows, test))]
const EXIT_ROOM_TIMEOUT: Duration = Duration::from_secs(1);

#[cfg(any(windows, test))]
const VOICE_RETIRE_TIMEOUT: Duration = Duration::from_secs(2);

#[cfg(any(windows, test))]
type VoiceNativeJob = Box<dyn FnOnce() + Send>;

#[cfg(any(windows, test))]
struct VoiceNativePending<T> {
    result: Arc<Mutex<Option<T>>>,
    consumed: std::sync::mpsc::Sender<()>,
}

#[cfg(any(windows, test))]
impl<T> VoiceNativePending<T> {
    fn take(self) -> Option<T> {
        let value = self.result.lock().ok()?.take();
        let _ = self.consumed.send(());
        value
    }
}

#[cfg(any(windows, test))]
struct VoiceNativeLane {
    tx: mpsc::UnboundedSender<VoiceNativeJob>,
}

#[cfg(any(windows, test))]
impl VoiceNativeLane {
    fn new() -> Self {
        let (tx, mut rx) = mpsc::unbounded_channel::<VoiceNativeJob>();
        tauri::async_runtime::spawn(async move {
            while let Some(job) = rx.recv().await {
                if let Err(error) = tauri::async_runtime::spawn_blocking(job).await {
                    log::warn!("OOPZ 原生语音任务失败：{error}");
                }
            }
        });
        Self { tx }
    }

    async fn start<T: Send + 'static>(
        &self,
        init: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        let (tx, rx) = oneshot::channel();
        let job: VoiceNativeJob = Box::new(move || {
            if tx.is_closed() {
                return;
            }
            let result = Arc::new(Mutex::new(Some(init())));
            let (consumed, done) = std::sync::mpsc::channel();
            let _ = tx.send(VoiceNativePending {
                result: result.clone(),
                consumed,
            });
            let _ = done.recv();
            if let Ok(mut held) = result.lock() {
                drop(held.take());
            }
        });
        if self.tx.send(job).is_err() {
            return None;
        }
        rx.await.ok()?.take()
    }

    async fn retire_wait(&self, value: impl Send + 'static, timeout: Duration) -> bool {
        let (done_tx, done_rx) = oneshot::channel::<()>();
        let job: VoiceNativeJob = Box::new(move || {
            drop(value);
            let _ = done_tx.send(());
        });
        if self.tx.send(job).is_err() {
            return false;
        }
        let ok = matches!(tokio::time::timeout(timeout, done_rx).await, Ok(Ok(())));
        if !ok {
            log::warn!("OOPZ Agora 语音释放超时，后续加入将在其完成后串行执行");
        }
        ok
    }
}

#[cfg(any(windows, test))]
async fn teardown_resources<R, E>(
    retire: R,
    capture: Option<crate::audio::capture::Capture>,
    playback: Option<crate::audio::output::Playback>,
    exit: E,
) where
    R: std::future::Future,
    E: std::future::Future,
{
    let _ = tokio::join!(
        retire,
        async {
            if let Some(c) = capture {
                let _ = c.stop().await;
            }
        },
        async {
            if let Some(p) = playback {
                p.stop().await;
            }
        },
        exit,
    );
}

#[cfg(any(windows, test))]
fn should_exit_room(outcome: &Outcome) -> bool {
    !matches!(
        outcome,
        Outcome::End(
            EndReason::Kicked | EndReason::Replaced | EndReason::Password | EndReason::Unauthorized,
            _,
        )
    )
}

#[cfg(any(windows, test))]
async fn exit_room_timeout<F, T, E>(fut: F) -> bool
where
    F: std::future::Future<Output = Result<T, E>>,
    E: std::fmt::Display,
{
    match tokio::time::timeout(EXIT_ROOM_TIMEOUT, fut).await {
        Ok(Ok(_)) => true,
        Ok(Err(e)) => {
            log::warn!("OOPZ 退出语音频道请求失败：{e}");
            false
        }
        Err(_) => {
            log::warn!("OOPZ 退出语音频道请求超时");
            false
        }
    }
}

#[cfg(any(windows, test))]
fn check_health_gap(
    health: &mut Health,
    now: Instant,
    wall: SystemTime,
    ctx_label: &str,
) -> Checked {
    let checked = health.check(now, wall);
    if let Some((mono, wall_gap)) = checked.gap {
        log::warn!(
            "OOPZ {ctx_label}间隔异常：单调 {}ms，系统 {}ms；媒体断开 {:?}",
            mono.as_millis(),
            wall_gap.as_millis(),
            health.down_for(now),
        );
    }
    checked
}

#[cfg(any(windows, test))]
fn check_voice_health(
    health: &mut Health,
    connected_at: Instant,
    now: Instant,
    wall: SystemTime,
) -> Option<Lost> {
    let checked = check_health_gap(health, now, wall, "语音检查");
    let problem = checked.problem?;
    log::warn!(
        "OOPZ 语音连接异常 {problem:?}，重建；已连接 {}s，媒体断开 {:?}",
        now.saturating_duration_since(connected_at).as_secs(),
        health.down_for(now),
    );
    Some(Lost {
        message: problem.message().into(),
        urgent: problem.urgent(),
        stable: now.saturating_duration_since(connected_at) >= health::STABLE_AFTER,
    })
}

#[cfg(any(windows, test))]
fn on_agora_connection_state(
    health: &mut Health,
    state: i32,
    reason: i32,
    connected_at: Instant,
    now: Instant,
) -> Option<Lost> {
    match state {
        5 => {
            log::warn!("OOPZ Agora 连接失败 state={state} reason={reason}");
            Some(Lost {
                message: format!("Agora 连接失败：{reason}"),
                urgent: false,
                stable: now.saturating_duration_since(connected_at) >= health::STABLE_AFTER,
            })
        }
        3 => {
            if let Some(d) = health.on_media(0, true, now) {
                log::info!(
                    "OOPZ Agora 媒体连接恢复，断开 {}ms reason={reason}",
                    d.as_millis()
                );
            }
            None
        }
        1 | 2 | 4 => {
            health.on_media(0, false, now);
            log::info!("OOPZ Agora 连接状态变更 state={state} reason={reason}");
            None
        }
        _ => {
            log::debug!("OOPZ Agora 未知连接状态 state={state} reason={reason}");
            None
        }
    }
}

#[cfg(any(windows, test))]
fn on_wake(
    health: &mut Health,
    connected_at: Instant,
    now: Instant,
    wall: SystemTime,
) -> Option<Lost> {
    let checked = check_health_gap(health, now, wall, "唤醒检查");
    let down = health.down_for(now);
    log::info!("主网关或系统网络已恢复；OOPZ 语音媒体断开 {down:?}");
    let slept = checked.problem == Some(Problem::Slept);
    if !slept && !health.disconnected() {
        return None;
    }
    let message = if slept {
        Problem::Slept.message()
    } else {
        "网络恢复后重新连接"
    };
    Some(Lost {
        message: message.into(),
        urgent: true,
        stable: now.saturating_duration_since(connected_at) >= health::STABLE_AFTER,
    })
}

#[cfg(windows)]
use win::drive;

#[cfg(windows)]
mod win {
    use std::collections::{HashMap, HashSet};
    use std::sync::{Arc, Mutex, OnceLock};
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use serde_json::Value;
    use tokio::sync::{broadcast, mpsc};

    use super::{
        Health, JoinWait, MicHooks, OopzVoiceContext, VOICE_RETIRE_TIMEOUT, VoiceNativeLane,
        await_with_offline_ctl, check_voice_health, drive_mic_actions, encode_data_stream_msg,
        exit_room_timeout, mic_retry_due, on_agora_connection_state, on_wake,
        parse_data_stream_msg, should_exit_room, teardown_resources, wait_for_join,
    };
    use crate::audio::capture::{AudioUplink, Capture, CaptureEvent, PcmUplink};
    use crate::audio::mic::{MicAction, MicCtl, MicStatus};
    use crate::audio::mixer::{Mixer, Throttle};
    use crate::audio::output::{OutputEvent, Playback};
    use crate::error::AppError;
    use crate::oopz::api::parse_rtc_binding;
    use crate::oopz::cache::{CachedPerson, OopzVoiceBusEvent};
    use crate::share::bridge::BridgeError;
    use crate::share::bridge::agora::{
        Voice as AgoraVoice, VoiceEvent as AgoraEvent, VoiceSink, voice_push_pcm,
    };
    use crate::voice::health::{DownStats, UpStats, quality};
    use crate::voice::{
        Ctl, EndReason, Lost, MicPrefs, Outcome, Peer, PeerPatch, Phase, Prefs, Sink, VoiceEvent,
        deafen_prefs, health, mute_prefs, output_event, prefs_get, supervise,
    };

    const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
    const HEALTH_TICK: Duration = Duration::from_secs(2);
    const DEVICE_RETRY_TICK: Duration = Duration::from_secs(2);
    const SPEAK_EVERY: Duration = Duration::from_millis(200);
    const SPEAK_HOLD: Duration = Duration::from_millis(450);

    struct OopzUplink;

    impl PcmUplink for OopzUplink {
        fn write_pcm(
            &self,
            pcm: &[i16],
            _duration: Duration,
            _level: u8,
            _skipped: u16,
        ) -> Result<(), String> {
            voice_push_pcm(pcm).map_err(|e| e.to_string())
        }
    }

    pub(super) async fn drive(
        ctx: OopzVoiceContext,
        ctl: mpsc::UnboundedReceiver<Ctl>,
        sink: Sink,
        prefs: Prefs,
    ) {
        let (s, p) = (sink.clone(), prefs.clone());
        let step = move |mut ctl: mpsc::UnboundedReceiver<Ctl>| {
            let (ctx, sink, prefs) = (ctx.clone(), s.clone(), p.clone());
            async move {
                let outcome = Box::pin(attempt(&ctx, &mut ctl, &sink, &prefs)).await;
                (outcome, ctl)
            }
        };
        supervise(ctl, &sink, &prefs, step).await;
    }

    fn now_ms() -> i64 {
        let ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        i64::try_from(ms).unwrap_or(i64::MAX)
    }

    fn val_str(v: Option<&Value>) -> String {
        match v {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        }
    }

    static VOICE_NATIVE: OnceLock<VoiceNativeLane> = OnceLock::new();

    fn voice_native() -> &'static VoiceNativeLane {
        VOICE_NATIVE.get_or_init(VoiceNativeLane::new)
    }

    async fn resolve_initial_peers(
        ctx: &OopzVoiceContext,
    ) -> (Vec<Peer>, HashMap<u32, String>, HashMap<String, u32>) {
        let mut peers = Vec::new();
        let mut uid_by_auid = HashMap::new();
        let mut auid_by_uid = HashMap::new();
        let Ok(raw) = ctx
            .api
            .voice_members_by_channels(&ctx.area_id, std::slice::from_ref(&ctx.channel_id))
            .await
        else {
            return (peers, uid_by_auid, auid_by_uid);
        };
        let list = raw
            .get("channelMembers")
            .and_then(|m| m.get(&ctx.channel_id))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let uids: Vec<String> = list
            .iter()
            .filter_map(|m| m.get("uid").and_then(Value::as_str).map(str::to_owned))
            .filter(|u| !u.is_empty())
            .collect();
        if !uids.is_empty()
            && let Ok(Value::Array(arr)) = ctx.api.person_infos(&uids).await
        {
            for p in arr {
                let uid = val_str(p.get("uid"));
                let pid = val_str(p.get("pid"));
                let cid = val_str(p.get("userCommonId"));
                let name = val_str(p.get("name"));
                let avatar = val_str(p.get("avatar"));
                if !uid.is_empty() {
                    ctx.cache.remember_person(CachedPerson {
                        uid,
                        pid,
                        common_id: cid,
                        name,
                        avatar,
                    });
                }
            }
        }
        for m in list {
            let uid = val_str(m.get("uid"));
            if uid.is_empty() || uid == ctx.self_uid {
                continue;
            }
            let cached = ctx.cache.person(&uid);
            let name = cached
                .as_ref()
                .map(|p| p.name.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| uid.chars().take(8).collect());
            let avatar = cached
                .as_ref()
                .map(|p| p.avatar.clone())
                .unwrap_or_default();
            if let Some(p) = &cached {
                let cid = if p.common_id.is_empty() {
                    &p.pid
                } else {
                    &p.common_id
                };
                if let Ok(auid) = cid.parse::<u32>() {
                    uid_by_auid.insert(auid, uid.clone());
                    auid_by_uid.insert(uid.clone(), auid);
                }
            }
            let join_voice = m
                .get("enterTime")
                .and_then(Value::as_str)
                .and_then(|s| s.parse::<u64>().ok())
                .or_else(|| m.get("enterTime").and_then(Value::as_u64));
            peers.push(Peer {
                join_voice,
                ..make_remote_peer(uid, name, avatar)
            });
        }
        (peers, uid_by_auid, auid_by_uid)
    }

    async fn resolve_remote_uid(ctx: &OopzVoiceContext, auid: u32) -> (String, String, String) {
        let key = auid.to_string();
        if let Some(uid) = ctx.cache.uid_for_common(&key)
            && let Some(p) = ctx.cache.person(&uid)
        {
            return (p.uid, p.name, p.avatar);
        }
        if let Ok(Value::Array(arr)) = ctx
            .api
            .person_infos_by_common(std::slice::from_ref(&key))
            .await
        {
            for item in arr {
                let uid = val_str(item.get("uid"));
                let pid = val_str(item.get("pid"));
                let cid = val_str(item.get("userCommonId"));
                let name = val_str(item.get("name"));
                let avatar = val_str(item.get("avatar"));
                if !uid.is_empty() {
                    let person = CachedPerson {
                        uid: uid.clone(),
                        pid,
                        common_id: cid,
                        name: name.clone(),
                        avatar: avatar.clone(),
                    };
                    ctx.cache.remember_person(person);
                    return (uid, name, avatar);
                }
            }
        }
        (key.clone(), key, String::new())
    }

    fn sync_mixer_prefs(mixer: &Mutex<Mixer>, p: &MicPrefs) {
        if let Ok(mut m) = mixer.lock() {
            m.set_volumes(&p.volumes);
            m.set_denoised(&p.denoised);
            m.set_master(p.master);
        }
    }

    fn make_remote_peer(id: String, name: String, avatar: String) -> Peer {
        Peer {
            id,
            name,
            avatar,
            device: "oopz".into(),
            mic_off: false,
            headset_off: false,
            permission_say: true,
            server_mute: false,
            server_deafen: false,
            join_voice: None,
        }
    }

    type UidByAuid = Arc<Mutex<HashMap<u32, String>>>;

    pub(super) fn classify_join_event(ev: &AgoraEvent) -> Option<JoinWait> {
        match ev {
            AgoraEvent::Joined(_) => Some(JoinWait::Ready),
            AgoraEvent::Error(code) => Some(JoinWait::Failed(format!("Agora 错误 {code}"))),
            AgoraEvent::ConnectionState { state: 5, reason } => {
                Some(JoinWait::Lost(format!("Agora 连接失败：{reason}")))
            }
            _ => None,
        }
    }

    async fn exit_room(ctx: &OopzVoiceContext) {
        let _ = exit_room_timeout(ctx.api.remove_from_channel(
            &ctx.area_id,
            &ctx.channel_id,
            &ctx.self_uid,
        ))
        .await;
    }

    async fn fail_before_voice(ctx: &OopzVoiceContext, outcome: Outcome) -> Outcome {
        exit_room(ctx).await;
        outcome
    }

    fn create_mixer(
        prefs: &Prefs,
        initial_uid_map: HashMap<u32, String>,
    ) -> (Arc<Mutex<Mixer>>, UidByAuid) {
        let mixer = Arc::new(Mutex::new(Mixer::with_decoder(|| None)));
        let p = prefs_get(prefs);
        if let Ok(mut m) = mixer.lock() {
            m.set_denoise_base(p.denoise.clone());
            for (auid, uid) in &initial_uid_map {
                m.ensure_pcm_track(*auid, uid);
            }
        }
        sync_mixer_prefs(&mixer, &p);
        (mixer, Arc::new(Mutex::new(initial_uid_map)))
    }

    fn make_voice_sink(
        events: mpsc::UnboundedSender<AgoraEvent>,
        mixer: &Arc<Mutex<Mixer>>,
        uid_by_auid: &UidByAuid,
    ) -> VoiceSink {
        let mixer_cb = mixer.clone();
        let uid_map_cb = uid_by_auid.clone();
        VoiceSink {
            events,
            pcm: Box::new(move |auid, samples, rate, channels| {
                let peer_uid = uid_map_cb
                    .lock()
                    .ok()
                    .and_then(|g| g.get(&auid).cloned())
                    .unwrap_or_else(|| auid.to_string());
                let pcm = super::normalize_downlink_pcm(samples, rate, channels);
                if let Ok(mut m) = mixer_cb.lock() {
                    m.ensure_pcm_track(auid, &peer_uid);
                    m.push_pcm_i16(auid, &pcm);
                }
            }),
        }
    }

    async fn attempt(
        ctx: &OopzVoiceContext,
        ctl: &mut mpsc::UnboundedReceiver<Ctl>,
        sink: &Sink,
        prefs: &Prefs,
    ) -> Outcome {
        let Some(ready) =
            await_with_offline_ctl(crate::share::agora_sdk::ensure_ready(), ctl, sink, prefs).await
        else {
            return Outcome::End(EndReason::Left, None);
        };
        if let Err(e) = ready {
            return Outcome::End(EndReason::JoinFailed, Some(e.to_string()));
        }
        let password = prefs_get(prefs).password.unwrap_or_default();
        let Some(enter_res) = await_with_offline_ctl(
            ctx.api.enter_channel(
                "VOICE",
                &ctx.area_id,
                &ctx.channel_id,
                "",
                "",
                &password,
                &ctx.self_pid,
            ),
            ctl,
            sink,
            prefs,
        )
        .await
        else {
            return Outcome::End(EndReason::Left, None);
        };
        let entered = match enter_res {
            Ok(v) => v,
            Err(AppError::Api {
                code: 40310,
                message,
            }) => {
                return Outcome::End(EndReason::Password, Some(message));
            }
            Err(AppError::Unauthorized(m)) => {
                return Outcome::End(EndReason::Unauthorized, Some(m));
            }
            Err(e) => return Outcome::End(EndReason::JoinFailed, Some(e.to_string())),
        };
        attempt_entered(ctx, &entered, ctl, sink, prefs).await
    }

    fn parse_entered(entered: &Value) -> Result<(String, String, String, bool), Outcome> {
        let room_id = val_str(entered.get("roomId"));
        let token = val_str(entered.get("supplierSign"));
        if room_id.is_empty() || token.is_empty() {
            return Err(Outcome::End(
                EndReason::JoinFailed,
                Some("语音房间凭据不完整".into()),
            ));
        }
        let app_id = parse_rtc_binding(&token)
            .map(|b| b.app_id)
            .map_err(|e| Outcome::End(EndReason::JoinFailed, Some(e.to_string())))?;
        let disable_to = entered
            .get("disableVoiceTo")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let server_disabled = disable_to > now_ms();
        log::info!(
            "OOPZ enter_channel 成功 room_id={room_id} server_disabled={server_disabled} disable_to={disable_to}"
        );
        Ok((app_id, room_id, token, server_disabled))
    }

    fn join_wait_outcome(wait: JoinWait) -> Option<Outcome> {
        match wait {
            JoinWait::Ready => None,
            JoinWait::Left => Some(Outcome::End(EndReason::Left, None)),
            JoinWait::Lost(message) => Some(Outcome::Lost(Lost {
                message,
                urgent: false,
                stable: false,
            })),
            JoinWait::Failed(message) => Some(Outcome::End(EndReason::JoinFailed, Some(message))),
        }
    }

    async fn attempt_entered(
        ctx: &OopzVoiceContext,
        entered: &Value,
        ctl: &mut mpsc::UnboundedReceiver<Ctl>,
        sink: &Sink,
        prefs: &Prefs,
    ) -> Outcome {
        let (app_id, room_id, token, server_disabled) = match parse_entered(entered) {
            Ok(v) => v,
            Err(outcome) => return fail_before_voice(ctx, outcome).await,
        };

        let Some((initial_peers, initial_uid_map, _initial_auid_map)) =
            await_with_offline_ctl(resolve_initial_peers(ctx), ctl, sink, prefs).await
        else {
            return fail_before_voice(ctx, Outcome::End(EndReason::Left, None)).await;
        };

        let (mixer, uid_by_auid) = create_mixer(prefs, initial_uid_map);
        let (agora_tx, mut agora_rx) = mpsc::unbounded_channel();
        let sink_join = make_voice_sink(agora_tx, &mixer, &uid_by_auid);

        let (app_c, room_c, pid_c, tok_c) = (app_id, room_id, ctx.self_pid.clone(), token);
        let Some(joined_res) = await_with_offline_ctl(
            voice_native()
                .start(move || AgoraVoice::join(&app_c, &room_c, &pid_c, &tok_c, sink_join)),
            ctl,
            sink,
            prefs,
        )
        .await
        else {
            return fail_before_voice(ctx, Outcome::End(EndReason::Left, None)).await;
        };
        let voice = match joined_res {
            Some(Ok(v)) => v,
            Some(Err(e)) => {
                return fail_before_voice(
                    ctx,
                    Outcome::End(EndReason::JoinFailed, Some(e.to_string())),
                )
                .await;
            }
            None => {
                return fail_before_voice(
                    ctx,
                    Outcome::End(EndReason::JoinFailed, Some("语音启动任务失败".into())),
                )
                .await;
            }
        };

        let bus_rx = ctx.cache.subscribe_voice_bus();
        let fail_outcome = join_wait_outcome(
            wait_for_join(&mut agora_rx, CONNECT_TIMEOUT, ctl, sink, prefs, |ev| {
                classify_join_event(&ev)
            })
            .await,
        );
        if let Some(outcome) = fail_outcome {
            let _ = tokio::join!(
                voice_native().retire_wait(voice, VOICE_RETIRE_TIMEOUT),
                exit_room(ctx),
            );
            return outcome;
        }

        let init = ConnectedInit {
            voice,
            mixer,
            uid_by_auid,
            initial_peers,
            server_disabled,
            agora_rx,
            bus_rx,
        };
        run_connected(ctx, init, ctl, sink, prefs).await
    }

    struct ConnectedInit {
        voice: AgoraVoice,
        mixer: Arc<Mutex<Mixer>>,
        uid_by_auid: UidByAuid,
        initial_peers: Vec<Peer>,
        server_disabled: bool,
        agora_rx: mpsc::UnboundedReceiver<AgoraEvent>,
        bus_rx: broadcast::Receiver<OopzVoiceBusEvent>,
    }

    struct SessionRx {
        cap: mpsc::UnboundedReceiver<CaptureEvent>,
        out: mpsc::UnboundedReceiver<OutputEvent>,
        lookup: mpsc::UnboundedReceiver<(u32, String, String, String)>,
        tok: mpsc::UnboundedReceiver<Result<String, String>>,
        agora: mpsc::UnboundedReceiver<AgoraEvent>,
        bus: broadcast::Receiver<OopzVoiceBusEvent>,
    }

    struct ConnectedSession<'a> {
        ctx: &'a OopzVoiceContext,
        prefs: &'a Prefs,
        sink: &'a Sink,
        pid_num: u64,
        voice: AgoraVoice,
        mixer: Arc<Mutex<Mixer>>,
        uid_by_auid: UidByAuid,
        mic_ctl: MicCtl,
        deafened: bool,
        server_disabled: bool,
        cap_tx: mpsc::UnboundedSender<CaptureEvent>,
        out_tx: mpsc::UnboundedSender<OutputEvent>,
        cap_epoch: u64,
        out_epoch: u64,
        mic_device: Option<String>,
        failed_at: Option<Instant>,
        capture: Option<Capture>,
        playback: Option<Playback>,
        connected_at: Instant,
        health: Health,
        known_peers: HashSet<String>,
        speaking_until: HashMap<String, Instant>,
        speak_throttle: Throttle,
        lookup_tx: mpsc::UnboundedSender<(u32, String, String, String)>,
        pending_lookups: HashSet<u32>,
        token_refreshing: bool,
        tok_tx: mpsc::UnboundedSender<Result<String, String>>,
    }

    impl<'a> ConnectedSession<'a> {
        fn effective_mute(&self) -> bool {
            self.mic_ctl.muted() || self.server_disabled
        }

        fn send_voice_state(&self) -> Result<(), BridgeError> {
            let ds = encode_data_stream_msg(
                &self.ctx.self_uid,
                self.pid_num,
                self.effective_mute(),
                self.deafened,
            );
            self.voice.send_data(&ds)
        }

        fn ensure_playback(&mut self) {
            if self.playback.is_none() {
                self.out_epoch += 1;
                self.playback = Some(Playback::start(
                    prefs_get(self.prefs).output,
                    self.mixer.clone(),
                    self.out_epoch,
                    self.out_tx.clone(),
                ));
            }
        }

        async fn apply_mic(&mut self, actions: Vec<MicAction>) -> (Option<String>, bool) {
            let mut hooks = WinMicHooks {
                voice: &mut self.voice,
                prefs: self.prefs,
                cap_tx: &self.cap_tx,
                cap_epoch: &mut self.cap_epoch,
                mic_device: &mut self.mic_device,
                capture: &mut self.capture,
                sink: self.sink,
            };
            drive_mic_actions(actions, &mut self.mic_ctl, self.server_disabled, &mut hooks).await
        }

        async fn sync_mic_change(
            &mut self,
            actions: Vec<MicAction>,
            err_ctx: &str,
        ) -> Option<String> {
            let (mut err, synced_mute) = self.apply_mic(actions).await;
            sync_muted_prefs(self.prefs, &self.mic_ctl);
            let eff_mute = self.effective_mute();
            if !synced_mute && let Err(e) = self.voice.set_mic_mute(eff_mute) {
                let msg = e.to_string();
                log::warn!("OOPZ {err_ctx} set_mic_mute({eff_mute}) 失败：{msg}");
                if err.is_none() {
                    err = Some(msg);
                }
            }
            err
        }

        fn resolve_peer_id(&self, auid: u32) -> String {
            self.uid_by_auid
                .lock()
                .ok()
                .and_then(|g| g.get(&auid).cloned())
                .unwrap_or_else(|| auid.to_string())
        }

        fn on_speak_tick(&mut self) {
            let now = Instant::now();
            self.speaking_until.retain(|_, until| *until > now);
            let mut ids: Vec<String> = self.speaking_until.keys().cloned().collect();
            if let Ok(m) = self.mixer.lock() {
                for p in m.speaking() {
                    if !ids.contains(&p) {
                        ids.push(p);
                    }
                }
            }
            ids.sort();
            if let Some(changed) = self.speak_throttle.update(now, ids) {
                (self.sink)(VoiceEvent::Speaking { ids: changed });
            }
        }

        async fn on_retry_tick(&mut self) {
            let Some(acts) = mic_retry_due(
                &mut self.mic_ctl,
                &mut self.failed_at,
                self.server_disabled,
                Instant::now(),
            ) else {
                return;
            };
            log::info!(
                "OOPZ 麦克风失败自动重试 server_disabled={} muted={} running={} actions={acts:?}",
                self.server_disabled,
                self.mic_ctl.muted(),
                self.mic_ctl.running()
            );
            let _ = self.apply_mic(acts).await;
            sync_muted_prefs(self.prefs, &self.mic_ctl);
        }

        async fn on_ctl(&mut self, c: Ctl) -> Option<Outcome> {
            match c {
                Ctl::Leave => return Some(Outcome::End(EndReason::Left, None)),
                Ctl::Mute(muted, reply) => self.on_mute_ctl(muted, reply).await,
                Ctl::Deafen(on, reply) => self.on_deafen_ctl(on, reply).await,
                Ctl::Source(src) => {
                    if let Ok(mut p) = self.prefs.lock() {
                        p.source = src;
                    }
                    let acts = self.mic_ctl.on_device_changed();
                    let _ = self.apply_mic(acts).await;
                }
                Ctl::Output(o) => {
                    if let Ok(mut p) = self.prefs.lock() {
                        p.output = o.clone();
                    }
                    if !self.deafened {
                        if let Some(p) = self.playback.take() {
                            p.stop().await;
                        }
                        self.out_epoch += 1;
                        self.playback = Some(Playback::start(
                            o,
                            self.mixer.clone(),
                            self.out_epoch,
                            self.out_tx.clone(),
                        ));
                    }
                }
                Ctl::Volume(peer, percent) => {
                    let clamped = percent.min(crate::audio::mixer::MAX_VOLUME);
                    if let Ok(mut p) = self.prefs.lock() {
                        p.volumes.insert(peer.clone(), clamped);
                    }
                    if let Ok(mut m) = self.mixer.lock() {
                        m.set_volume(&peer, clamped);
                    }
                }
                Ctl::PeerDenoise(peer, on) => {
                    if let Ok(mut p) = self.prefs.lock() {
                        if on {
                            p.denoised.insert(peer.clone());
                        } else {
                            p.denoised.remove(&peer);
                        }
                    }
                    if let Ok(mut m) = self.mixer.lock() {
                        m.set_peer_denoise(&peer, on);
                    }
                }
                Ctl::Master(percent) => {
                    let clamped = percent.min(crate::audio::mixer::MAX_VOLUME);
                    if let Ok(mut p) = self.prefs.lock() {
                        p.master = clamped;
                    }
                    if let Ok(mut m) = self.mixer.lock() {
                        m.set_master(clamped);
                    }
                }
                Ctl::Wake => {
                    return on_wake(
                        &mut self.health,
                        self.connected_at,
                        Instant::now(),
                        SystemTime::now(),
                    )
                    .map(Outcome::Lost);
                }
                #[cfg(any(test, feature = "test-media"))]
                Ctl::Fault(f) => {
                    return Some(match f {
                        crate::voice::Fault::CloseSignal => Outcome::Lost(Lost {
                            message: "模拟语音连接断开".into(),
                            urgent: false,
                            stable: self.connected_at.elapsed() >= health::STABLE_AFTER,
                        }),
                        crate::voice::Fault::Sleep => Outcome::Lost(Lost {
                            message: "系统唤醒后重新连接".into(),
                            urgent: true,
                            stable: self.connected_at.elapsed() >= health::STABLE_AFTER,
                        }),
                        crate::voice::Fault::FailJoin => {
                            Outcome::End(EndReason::JoinFailed, Some("模拟加入失败".into()))
                        }
                    });
                }
            }
            None
        }

        async fn on_mute_ctl(
            &mut self,
            muted: bool,
            reply: tokio::sync::oneshot::Sender<crate::error::AppResult<()>>,
        ) {
            if mute_prefs(self.prefs, muted) {
                self.deafened = false;
                if let Err(e) = self.voice.set_deafen(false) {
                    log::warn!("OOPZ 取消静音连带恢复听筒 set_deafen(false) 失败：{e}");
                }
                self.ensure_playback();
            }
            if muted {
                self.failed_at = None;
            }
            let acts = self.mic_ctl.set_muted(muted);
            log::info!(
                "OOPZ 控制闭麦 muted={muted} server_disabled={} mic_muted={} running={} actions={acts:?}",
                self.server_disabled,
                self.mic_ctl.muted(),
                self.mic_ctl.running()
            );
            let err = self.sync_mic_change(acts, "同步").await;
            let eff_mute = self.effective_mute();
            let ds_res = self.send_voice_state();
            log::info!(
                "OOPZ 闭麦同步完成 eff_mute={eff_mute} deafened={} mic_muted={} running={} send_data={:?}",
                self.deafened,
                self.mic_ctl.muted(),
                self.mic_ctl.running(),
                ds_res.as_ref().err()
            );
            let _ = reply.send(err.map_or(Ok(()), |e| Err(AppError::Other(e))));
        }

        async fn on_deafen_ctl(
            &mut self,
            on: bool,
            reply: tokio::sync::oneshot::Sender<crate::error::AppResult<()>>,
        ) {
            let change = deafen_prefs(self.prefs, on);
            self.deafened = on;
            let mut err = self.voice.set_deafen(on).err().map(|e| {
                let msg = e.to_string();
                log::warn!("OOPZ set_deafen({on}) 失败：{msg}");
                msg
            });
            log::info!("OOPZ 控制关耳机 deafened={on} mic_change={change:?}");
            if on {
                if let Some(p) = self.playback.take() {
                    p.stop().await;
                }
                if let Ok(mut m) = self.mixer.lock() {
                    m.clear_all();
                }
                (self.sink)(output_event(true, false, None, None));
            } else {
                self.ensure_playback();
            }
            if let Some(muted) = change {
                if muted {
                    self.failed_at = None;
                }
                let acts = self.mic_ctl.set_muted(muted);
                log::info!(
                    "OOPZ 听筒联动闭麦 muted={muted} server_disabled={} mic_muted={} running={} actions={acts:?}",
                    self.server_disabled,
                    self.mic_ctl.muted(),
                    self.mic_ctl.running()
                );
                let mic_err = self.sync_mic_change(acts, "听筒联动").await;
                if err.is_none() {
                    err = mic_err;
                }
            }
            let eff_mute = self.effective_mute();
            let ds_res = self.send_voice_state();
            log::info!(
                "OOPZ 关耳机同步完成 eff_mute={eff_mute} deafened={} mic_muted={} running={} send_data={:?}",
                self.deafened,
                self.mic_ctl.muted(),
                self.mic_ctl.running(),
                ds_res.as_ref().err()
            );
            let _ = reply.send(err.map_or(Ok(()), |e| Err(AppError::Other(e))));
        }

        async fn on_capture_event(&mut self, ev: CaptureEvent) {
            match ev {
                CaptureEvent::Started { epoch, device } if epoch == self.cap_epoch => {
                    self.failed_at = None;
                    let acts = self.mic_ctl.on_started(Some(device.clone()));
                    log::info!(
                        "OOPZ CaptureEvent::Started epoch={epoch} device={device} mic_muted={} running={} actions={acts:?}",
                        self.mic_ctl.muted(),
                        self.mic_ctl.running()
                    );
                    let _ = self.apply_mic(acts).await;
                }
                CaptureEvent::Failed {
                    epoch,
                    status,
                    message,
                } if epoch == self.cap_epoch => {
                    self.failed_at = matches!(status, MicStatus::NoDevice | MicStatus::DeviceLost)
                        .then(Instant::now);
                    let acts = self.mic_ctl.on_failed(status, message.clone());
                    log::warn!(
                        "OOPZ CaptureEvent::Failed epoch={epoch} status={status:?} message={message} retry_armed={} mic_muted={} running={} actions={acts:?}",
                        self.failed_at.is_some(),
                        self.mic_ctl.muted(),
                        self.mic_ctl.running()
                    );
                    let _ = self.apply_mic(acts).await;
                }
                CaptureEvent::Level { epoch, level } if epoch == self.cap_epoch => {
                    (self.sink)(VoiceEvent::MicLevel { level });
                }
                _ => {}
            }
        }

        fn on_output_event(&self, ev: OutputEvent) {
            match ev {
                OutputEvent::Started { epoch, device } if epoch == self.out_epoch => {
                    (self.sink)(output_event(self.deafened, true, Some(device), None));
                }
                OutputEvent::Failed { epoch, message } if epoch == self.out_epoch => {
                    (self.sink)(output_event(self.deafened, false, None, Some(message)));
                }
                _ => {}
            }
        }

        fn on_lookup(&mut self, auid: u32, uid: String, name: String, avatar: String) {
            self.pending_lookups.remove(&auid);
            if let Ok(mut g) = self.uid_by_auid.lock() {
                g.insert(auid, uid.clone());
            }
            if let Ok(mut m) = self.mixer.lock() {
                m.ensure_pcm_track(auid, &uid);
            }
            if self.known_peers.insert(uid.clone()) {
                (self.sink)(VoiceEvent::PeerJoined {
                    peer: make_remote_peer(uid, name, avatar),
                });
            }
        }

        fn on_token_refresh(&mut self, res: Result<String, String>) -> Option<Outcome> {
            self.token_refreshing = false;
            match res {
                Ok(new_tok) => {
                    if let Err(e) = self.voice.token(&new_tok) {
                        log::warn!("OOPZ 语音续期失败：{e}");
                    }
                    None
                }
                Err(e) => Some(Outcome::Lost(Lost {
                    message: format!("OOPZ 语音令牌续期失败：{e}"),
                    urgent: false,
                    stable: self.connected_at.elapsed() >= health::STABLE_AFTER,
                })),
            }
        }

        fn on_agora_user_joined(&mut self, auid: u32) {
            let existing = self
                .uid_by_auid
                .lock()
                .ok()
                .and_then(|g| g.get(&auid).cloned());
            if let Some(uid) = existing {
                if let Ok(mut m) = self.mixer.lock() {
                    m.ensure_pcm_track(auid, &uid);
                }
                if self.known_peers.insert(uid.clone()) {
                    let p = self.ctx.cache.person(&uid);
                    let name = p.as_ref().map_or_else(|| uid.clone(), |x| x.name.clone());
                    let avatar = p.map(|x| x.avatar).unwrap_or_default();
                    (self.sink)(VoiceEvent::PeerJoined {
                        peer: make_remote_peer(uid, name, avatar),
                    });
                }
            } else if self.pending_lookups.insert(auid) {
                let c = self.ctx.clone();
                let tx = self.lookup_tx.clone();
                tauri::async_runtime::spawn(async move {
                    let (uid, name, avatar) = resolve_remote_uid(&c, auid).await;
                    let _ = tx.send((auid, uid, name, avatar));
                });
            }
        }

        fn request_token_refresh(&mut self) {
            self.token_refreshing = true;
            let c = self.ctx.clone();
            let tx = self.tok_tx.clone();
            let pw = prefs_get(self.prefs).password.unwrap_or_default();
            tauri::async_runtime::spawn(async move {
                let r = c
                    .api
                    .enter_channel("VOICE", &c.area_id, &c.channel_id, "", "", &pw, &c.self_pid)
                    .await
                    .and_then(|v| {
                        let t = val_str(v.get("supplierSign"));
                        if t.is_empty() {
                            Err(AppError::Format("续期令牌为空".into()))
                        } else {
                            Ok(t)
                        }
                    })
                    .map_err(|e| e.to_string());
                let _ = tx.send(r);
            });
        }

        fn on_agora_event(&mut self, ev: AgoraEvent) -> Option<Outcome> {
            match ev {
                AgoraEvent::UserJoined(auid) => self.on_agora_user_joined(auid),
                AgoraEvent::UserOffline { uid: auid, .. } => {
                    if let Ok(mut m) = self.mixer.lock() {
                        m.remove_track(auid);
                    }
                    let removed = self
                        .uid_by_auid
                        .lock()
                        .ok()
                        .and_then(|mut g| g.remove(&auid));
                    if let Some(uid) = removed {
                        self.known_peers.remove(&uid);
                        self.speaking_until.remove(&uid);
                        (self.sink)(VoiceEvent::PeerLeft { id: uid });
                    }
                }
                AgoraEvent::DataStream {
                    uid: auid, data, ..
                } => {
                    if let Some(ds) = parse_data_stream_msg(&data) {
                        let peer_id = if ds.uid.is_empty() {
                            self.resolve_peer_id(auid)
                        } else {
                            ds.uid
                        };
                        if !peer_id.is_empty() {
                            let mic_off = ds.m.map(|v| v != 0);
                            let headset_off = ds.hm.map(|v| v != 0);
                            log::info!(
                                "OOPZ 收到成员数据流 auid={auid} peer_id={peer_id} mic_off={mic_off:?} headset_off={headset_off:?}"
                            );
                            (self.sink)(VoiceEvent::PeerChanged {
                                patch: PeerPatch {
                                    id: peer_id,
                                    mic_off,
                                    headset_off,
                                    ..PeerPatch::default()
                                },
                            });
                        }
                    }
                }
                AgoraEvent::Volume {
                    uid: auid, volume, ..
                } => {
                    if volume > 5 {
                        let peer_id = if auid == 0 {
                            self.ctx.self_uid.clone()
                        } else {
                            self.resolve_peer_id(auid)
                        };
                        self.speaking_until
                            .insert(peer_id, Instant::now() + SPEAK_HOLD);
                    }
                }
                AgoraEvent::RtcStats {
                    rtt_ms,
                    tx_kbps,
                    rx_kbps: _,
                    tx_loss,
                } => {
                    let loss = f64::from(tx_loss) / 100.0;
                    let down = if let Ok(m) = self.mixer.lock() {
                        let (stats, depth) = m.stats();
                        DownStats::from_jitter(&stats, depth)
                    } else {
                        DownStats::default()
                    };
                    (self.sink)(VoiceEvent::Link {
                        quality: quality(None, Some(loss)),
                        up: Some(UpStats {
                            score: 10u8.saturating_sub(tx_loss / 10),
                            loss,
                            packets: 0,
                            lost: 0,
                            bitrate: u64::from(tx_kbps),
                        }),
                        rtt: Some(rtt_ms),
                        down,
                    });
                }
                AgoraEvent::TokenWillExpire | AgoraEvent::RequestToken
                    if !self.token_refreshing =>
                {
                    self.request_token_refresh();
                }
                AgoraEvent::ConnectionState { state, reason } => {
                    return on_agora_connection_state(
                        &mut self.health,
                        state,
                        reason,
                        self.connected_at,
                        Instant::now(),
                    )
                    .map(Outcome::Lost);
                }
                _ => {}
            }
            None
        }

        async fn on_voice_disabled(&mut self, area: String, disable_to: i64) {
            let next_disabled = disable_to > now_ms();
            log::info!(
                "OOPZ 收到禁麦控制事件 area={area} disable_to={disable_to} next_disabled={next_disabled} prev_disabled={}",
                self.server_disabled
            );
            if next_disabled != self.server_disabled {
                self.server_disabled = next_disabled;
                let acts = self.mic_ctl.set_say(!self.server_disabled);
                log::info!(
                    "OOPZ MicCtl::set_say say={} mic_muted={} running={} actions={acts:?}",
                    !self.server_disabled,
                    self.mic_ctl.muted(),
                    self.mic_ctl.running()
                );
                let _ = self.sync_mic_change(acts, "禁麦同步").await;
                let eff_mute = self.effective_mute();
                let ds_res = self.send_voice_state();
                log::info!(
                    "OOPZ 禁麦状态同步完成 eff_mute={eff_mute} permission_say={} server_mute={} send_data={:?}",
                    !self.server_disabled,
                    self.server_disabled,
                    ds_res.as_ref().err()
                );
                (self.sink)(VoiceEvent::PeerChanged {
                    patch: PeerPatch {
                        id: self.ctx.self_uid.clone(),
                        mic_off: Some(eff_mute),
                        permission_say: Some(!self.server_disabled),
                        server_mute: Some(self.server_disabled),
                        ..PeerPatch::default()
                    },
                });
            }
        }

        fn on_peer_state(&mut self, uid: String, joined: bool) {
            if joined {
                if let Some(p) = self.ctx.cache.person(&uid) {
                    let cid = if p.common_id.is_empty() {
                        &p.pid
                    } else {
                        &p.common_id
                    };
                    if let Ok(auid) = cid.parse::<u32>() {
                        if let Ok(mut g) = self.uid_by_auid.lock() {
                            g.insert(auid, uid.clone());
                        }
                        if let Ok(mut m) = self.mixer.lock() {
                            m.ensure_pcm_track(auid, &uid);
                        }
                    }
                    if self.known_peers.insert(uid.clone()) {
                        (self.sink)(VoiceEvent::PeerJoined {
                            peer: make_remote_peer(uid, p.name, p.avatar),
                        });
                    }
                }
            } else if self.known_peers.remove(&uid) {
                self.speaking_until.remove(&uid);
                if let Ok(mut m) = self.mixer.lock() {
                    m.remove_peer(&uid);
                }
                (self.sink)(VoiceEvent::PeerLeft { id: uid });
            }
        }

        async fn on_bus_event(&mut self, ev: OopzVoiceBusEvent) -> Option<Outcome> {
            match ev {
                OopzVoiceBusEvent::VoiceDisabled { area, disable_to }
                    if area == self.ctx.area_id =>
                {
                    self.on_voice_disabled(area, disable_to).await;
                }
                OopzVoiceBusEvent::Kicked { area, channel }
                    if channel == self.ctx.channel_id
                        && (area.is_empty() || area == self.ctx.area_id) =>
                {
                    log::info!("OOPZ 收到踢出语音频道事件 area={area} channel={channel}");
                    return Some(Outcome::End(
                        EndReason::Kicked,
                        Some("已被移出语音频道".into()),
                    ));
                }
                OopzVoiceBusEvent::Moved { area, to }
                    if area == self.ctx.area_id && to != self.ctx.channel_id =>
                {
                    log::info!("OOPZ 收到移动语音频道事件 area={area} to={to}");
                    return Some(Outcome::End(EndReason::Replaced, None));
                }
                OopzVoiceBusEvent::PeerState {
                    area,
                    channel,
                    uid,
                    joined,
                } if area == self.ctx.area_id
                    && channel == self.ctx.channel_id
                    && uid != self.ctx.self_uid =>
                {
                    log::info!(
                        "OOPZ 收到成员语音频道事件 area={area} channel={channel} uid={uid} joined={joined}"
                    );
                    self.on_peer_state(uid, joined);
                }
                _ => {}
            }
            None
        }

        async fn start(
            ctx: &'a OopzVoiceContext,
            init: ConnectedInit,
            sink: &'a Sink,
            prefs: &'a Prefs,
        ) -> (Self, SessionRx) {
            let initial_prefs = prefs_get(prefs);
            sync_mixer_prefs(&init.mixer, &initial_prefs);
            let mic_ctl = MicCtl::new(initial_prefs.muted);
            let deafened = initial_prefs.deafen.on();
            let pid_num = ctx.self_pid.parse::<u64>().unwrap_or(0);
            let (cap_tx, cap_rx) = mpsc::unbounded_channel();
            let (out_tx, out_rx) = mpsc::unbounded_channel();
            let (lookup_tx, lookup_rx) = mpsc::unbounded_channel();
            let (tok_tx, tok_rx) = mpsc::unbounded_channel();
            let connected_at = Instant::now();
            let mut health = Health::default();
            health.check(connected_at, SystemTime::now());
            let known_peers: HashSet<String> =
                init.initial_peers.iter().map(|p| p.id.clone()).collect();

            let mut session = Self {
                ctx,
                prefs,
                sink,
                pid_num,
                voice: init.voice,
                mixer: init.mixer,
                uid_by_auid: init.uid_by_auid,
                mic_ctl,
                deafened,
                server_disabled: init.server_disabled,
                cap_tx,
                out_tx,
                cap_epoch: 0,
                out_epoch: 0,
                mic_device: None,
                failed_at: None,
                capture: None,
                playback: None,
                connected_at,
                health,
                known_peers,
                speaking_until: HashMap::new(),
                speak_throttle: Throttle::new(SPEAK_EVERY),
                lookup_tx,
                pending_lookups: HashSet::new(),
                token_refreshing: false,
                tok_tx,
            };
            session.emit_initial_connected(&init.initial_peers);
            let actions = session
                .mic_ctl
                .on_connected(!session.server_disabled, false);
            log::info!(
                "OOPZ MicCtl::on_connected say={} muted={} running={} actions={actions:?}",
                !session.server_disabled,
                session.mic_ctl.muted(),
                session.mic_ctl.running()
            );
            let _ = session.apply_mic(actions).await;
            if session.deafened {
                sink(output_event(true, false, None, None));
            } else {
                session.ensure_playback();
            }
            let rx = SessionRx {
                cap: cap_rx,
                out: out_rx,
                lookup: lookup_rx,
                tok: tok_rx,
                agora: init.agora_rx,
                bus: init.bus_rx,
            };
            (session, rx)
        }

        fn emit_initial_connected(&self, initial_peers: &[Peer]) {
            let eff_mute = self.effective_mute();
            let mute_rc = self.voice.set_mic_mute(eff_mute);
            let deaf_rc = self.voice.set_deafen(self.deafened);
            let ds_rc = self.send_voice_state();
            log::info!(
                "OOPZ 初始媒体状态 effective_mute={eff_mute} mic_muted={} server_disabled={} deafened={} set_mic_mute={:?} set_deafen={:?} send_data={:?}",
                self.mic_ctl.muted(),
                self.server_disabled,
                self.deafened,
                mute_rc.as_ref().err(),
                deaf_rc.as_ref().err(),
                ds_rc.as_ref().err()
            );
            let me_peer = Peer {
                id: self.ctx.self_uid.clone(),
                name: self.ctx.self_name.clone(),
                avatar: self.ctx.self_avatar.clone(),
                device: "oopz".into(),
                mic_off: eff_mute,
                headset_off: self.deafened,
                permission_say: !self.server_disabled,
                server_mute: self.server_disabled,
                server_deafen: false,
                join_voice: None,
            };
            (self.sink)(VoiceEvent::state(Phase::Connected, None, None));
            (self.sink)(VoiceEvent::Joined {
                me: me_peer,
                peers: initial_peers.to_vec(),
            });
        }

        async fn teardown(mut self, ctx: &OopzVoiceContext, exit: bool) {
            let _ = self.mic_ctl.on_disconnected();
            let capture = self.capture.take();
            let playback = self.playback.take();
            let voice = self.voice;
            teardown_resources(
                voice_native().retire_wait(voice, VOICE_RETIRE_TIMEOUT),
                capture,
                playback,
                async {
                    if exit {
                        exit_room(ctx).await;
                    }
                },
            )
            .await;
            if let Ok(mut m) = self.mixer.lock() {
                m.reset();
            }
            if !self.speak_throttle.is_idle() {
                (self.sink)(VoiceEvent::Speaking { ids: Vec::new() });
            }
        }
    }

    async fn run_connected(
        ctx: &OopzVoiceContext,
        init: ConnectedInit,
        ctl: &mut mpsc::UnboundedReceiver<Ctl>,
        sink: &Sink,
        prefs: &Prefs,
    ) -> Outcome {
        let (mut session, mut rx) = ConnectedSession::start(ctx, init, sink, prefs).await;
        let mut health_tick = tokio::time::interval(HEALTH_TICK);
        health_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut speak_tick = tokio::time::interval(Duration::from_millis(120));
        let mut retry_tick = tokio::time::interval(DEVICE_RETRY_TICK);
        retry_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

        let outcome = loop {
            tokio::select! {
                _ = health_tick.tick() => {
                    if let Some(lost) = check_voice_health(&mut session.health, session.connected_at, Instant::now(), SystemTime::now()) {
                        break Outcome::Lost(lost);
                    }
                }
                _ = retry_tick.tick() => session.on_retry_tick().await,
                _ = speak_tick.tick() => session.on_speak_tick(),
                c = ctl.recv() => match c {
                    Some(c) => if let Some(out) = session.on_ctl(c).await {
                        break out;
                    },
                    None => break Outcome::End(EndReason::Left, None),
                },
                Some(ev) = rx.cap.recv() => session.on_capture_event(ev).await,
                Some(ev) = rx.out.recv() => session.on_output_event(ev),
                Some((auid, uid, name, avatar)) = rx.lookup.recv() => session.on_lookup(auid, uid, name, avatar),
                Some(res) = rx.tok.recv() => if let Some(out) = session.on_token_refresh(res) {
                    break out;
                },
                ev = rx.agora.recv() => match ev {
                    Some(ev) => if let Some(out) = session.on_agora_event(ev) {
                        break out;
                    },
                    None => break Outcome::Lost(Lost {
                        message: "Agora 事件通道断开".into(),
                        urgent: false,
                        stable: session.connected_at.elapsed() >= health::STABLE_AFTER,
                    }),
                },
                ev = rx.bus.recv() => if let Ok(ev) = ev
                    && let Some(out) = session.on_bus_event(ev).await
                {
                    break out;
                },
            }
        };

        let exit = should_exit_room(&outcome);
        session.teardown(ctx, exit).await;
        outcome
    }

    fn sync_muted_prefs(prefs: &Prefs, mic_ctl: &MicCtl) {
        if mic_ctl.muted()
            && let Ok(mut p) = prefs.lock()
        {
            p.muted = true;
        }
    }

    struct WinMicHooks<'a> {
        voice: &'a mut AgoraVoice,
        prefs: &'a Prefs,
        cap_tx: &'a mpsc::UnboundedSender<CaptureEvent>,
        cap_epoch: &'a mut u64,
        mic_device: &'a mut Option<String>,
        capture: &'a mut Option<Capture>,
        sink: &'a Sink,
    }

    impl MicHooks for WinMicHooks<'_> {
        fn start_capture(&mut self) {
            *self.cap_epoch += 1;
            *self.mic_device = None;
            let p = prefs_get(self.prefs);
            log::info!(
                "OOPZ 启动麦克风采集 epoch={} source={:?} denoise={}({:?}) gain={}",
                *self.cap_epoch,
                p.source,
                p.denoise.on(),
                p.denoise.mode(),
                p.gain.percent()
            );
            *self.capture = Some(Capture::start(
                p.source,
                p.gain,
                p.denoise,
                AudioUplink::Pcm(Arc::new(OopzUplink)),
                p.talk,
                *self.cap_epoch,
                self.cap_tx.clone(),
            ));
        }

        async fn stop_capture(&mut self) {
            if let Some(c) = self.capture.take() {
                let dropped = c.stop().await;
                log::info!(
                    "OOPZ 停止麦克风采集 epoch={} dropped={dropped}",
                    *self.cap_epoch
                );
            }
            *self.mic_device = None;
        }

        fn set_mic_mute(&mut self, muted: bool) -> Result<(), String> {
            let res = self.voice.set_mic_mute(muted).map_err(|e| e.to_string());
            match &res {
                Ok(()) => log::info!("OOPZ Agora set_mic_mute({muted}) 成功"),
                Err(e) => log::warn!("OOPZ Agora set_mic_mute({muted}) 失败：{e}"),
            }
            res
        }

        fn report(&mut self, status: MicStatus, muted: bool, message: Option<String>) {
            let (device, msg) = if status == MicStatus::Active {
                self.mic_device.clone_from(&message);
                (message, None)
            } else {
                (self.mic_device.clone(), message)
            };
            log::info!(
                "OOPZ 麦克风状态事件 status={status:?} muted={muted} device={device:?} message={msg:?}"
            );
            (self.sink)(VoiceEvent::Mic {
                status,
                muted,
                device,
                message: msg,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_oopz_data_stream() {
        let payload = encode_data_stream_msg("u-1", 871_355_211, true, false);
        let parsed = parse_data_stream_msg(&payload).unwrap();
        assert_eq!(parsed.uid, "u-1");
        assert_eq!(parsed.cid, Some(871_355_211));
        assert_eq!(parsed.m, Some(1));
        assert_eq!(parsed.hm, Some(0));
    }

    #[test]
    fn rejects_invalid_data_stream_json() {
        assert!(parse_data_stream_msg(b"not-json").is_none());
        assert!(parse_data_stream_msg(br#"{"m":1}"#).is_none());
    }

    #[test]
    fn downlink_pcm_resamples_non_48k_rates_and_mixes_channels() {
        let passthrough = normalize_downlink_pcm(&[100, -200, 300], 48_000, 1);
        assert!(matches!(passthrough, std::borrow::Cow::Borrowed(_)));
        assert_eq!(passthrough.as_ref(), &[100, -200, 300]);

        let ramp_16k: Vec<i16> = (0..160).map(|i| i * 100).collect();
        let up = normalize_downlink_pcm(&ramp_16k, 16_000, 1);
        assert_eq!(up.len(), 480);
        assert_eq!(up[0], 0);
        assert_eq!(up[3], 100);
        assert_eq!(up[6], 200);
        assert!(up.windows(2).all(|w| w[1] >= w[0]));

        let stereo_24k: Vec<i16> = (0..240).flat_map(|i| [i * 10, i * 30]).collect();
        let out = normalize_downlink_pcm(&stereo_24k, 24_000, 2);
        assert_eq!(out.len(), 480);
        assert_eq!(out[0], 0);
        assert_eq!(out[2], 20);
        assert_eq!(out[4], 40);

        let down_96k: Vec<i16> = (0..960).map(|i| i16::try_from(i * 10).unwrap()).collect();
        let down = normalize_downlink_pcm(&down_96k, 96_000, 1);
        assert_eq!(down.len(), 480);
        assert_eq!(down[0], 0);
        assert_eq!(down[1], 20);
    }

    #[derive(Default)]
    struct MockMicHooks {
        capturing: bool,
        starts: usize,
        stops: usize,
        mute_calls: Vec<bool>,
        fail_unmute: bool,
        reports: Vec<(MicStatus, bool, Option<String>)>,
    }

    impl MicHooks for MockMicHooks {
        fn start_capture(&mut self) {
            self.capturing = true;
            self.starts += 1;
        }

        fn stop_capture(&mut self) -> impl std::future::Future<Output = ()> {
            if self.capturing {
                self.capturing = false;
                self.stops += 1;
            }
            std::future::ready(())
        }

        fn set_mic_mute(&mut self, muted: bool) -> Result<(), String> {
            self.mute_calls.push(muted);
            if !muted && self.fail_unmute {
                return Err("agora mute err".into());
            }
            Ok(())
        }

        fn report(&mut self, status: MicStatus, muted: bool, message: Option<String>) {
            self.reports.push((status, muted, message));
        }
    }

    #[tokio::test]
    async fn unmuted_join_mute_then_unmute_restarts_capture() {
        let mut mic_ctl = MicCtl::new(false);
        let mut hooks = MockMicHooks::default();

        let (err, synced) = drive_mic_actions(
            mic_ctl.on_connected(true, false),
            &mut mic_ctl,
            false,
            &mut hooks,
        )
        .await;
        assert!(err.is_none());
        assert!(!synced);
        assert!(hooks.capturing);
        assert_eq!(hooks.starts, 1);
        assert!(mic_ctl.running());
        assert!(!mic_ctl.muted());

        let (err, synced) =
            drive_mic_actions(mic_ctl.set_muted(true), &mut mic_ctl, false, &mut hooks).await;
        assert!(err.is_none());
        assert!(synced);
        assert!(!hooks.capturing);
        assert_eq!(hooks.stops, 1);
        assert_eq!(hooks.mute_calls, vec![true]);
        assert!(!mic_ctl.running());
        assert!(mic_ctl.muted());

        let (err, synced) =
            drive_mic_actions(mic_ctl.set_muted(false), &mut mic_ctl, false, &mut hooks).await;
        assert!(err.is_none());
        assert!(synced);
        assert!(hooks.capturing);
        assert_eq!(hooks.starts, 2);
        assert_eq!(hooks.mute_calls, vec![true, false]);
        assert!(mic_ctl.running());
        assert!(!mic_ctl.muted());
    }

    #[tokio::test]
    async fn muted_join_then_unmute_resumes_agora_and_starts_capture() {
        let mut mic_ctl = MicCtl::new(true);
        let mut hooks = MockMicHooks::default();

        let (err, synced) = drive_mic_actions(
            mic_ctl.on_connected(true, false),
            &mut mic_ctl,
            false,
            &mut hooks,
        )
        .await;
        assert!(err.is_none());
        assert!(synced);
        assert!(!hooks.capturing);
        assert_eq!(hooks.starts, 0);
        assert_eq!(hooks.mute_calls, vec![true]);
        assert!(!mic_ctl.running());
        assert!(mic_ctl.muted());

        let (err, synced) =
            drive_mic_actions(mic_ctl.set_muted(false), &mut mic_ctl, false, &mut hooks).await;
        assert!(err.is_none());
        assert!(synced);
        assert!(hooks.capturing);
        assert_eq!(hooks.starts, 1);
        assert_eq!(hooks.mute_calls, vec![true, false]);
        assert!(mic_ctl.running());
        assert!(!mic_ctl.muted());
    }

    #[tokio::test]
    async fn unmute_error_reverts_mic_ctl_to_muted_without_starting_capture() {
        let mut mic_ctl = MicCtl::new(true);
        let mut hooks = MockMicHooks {
            fail_unmute: true,
            ..MockMicHooks::default()
        };

        let _ = drive_mic_actions(
            mic_ctl.on_connected(true, false),
            &mut mic_ctl,
            false,
            &mut hooks,
        )
        .await;
        hooks.reports.clear();

        let (err, synced) =
            drive_mic_actions(mic_ctl.set_muted(false), &mut mic_ctl, false, &mut hooks).await;
        assert_eq!(err.as_deref(), Some("agora mute err"));
        assert!(synced);
        assert!(!hooks.capturing);
        assert_eq!(hooks.starts, 0);
        assert!(mic_ctl.muted());
        assert!(!mic_ctl.running());
        assert_eq!(
            hooks.reports.last().map(|(s, m, _)| (*s, *m)),
            Some((MicStatus::Muted, true))
        );
    }

    #[tokio::test]
    async fn device_retry_triggers_after_retry_window_unless_muted_or_server_disabled() {
        let mut mic_ctl = MicCtl::new(false);
        let mut hooks = MockMicHooks::default();
        let _ = drive_mic_actions(
            mic_ctl.on_connected(true, false),
            &mut mic_ctl,
            false,
            &mut hooks,
        )
        .await;
        let _ = drive_mic_actions(
            mic_ctl.on_failed(MicStatus::NoDevice, "none".into()),
            &mut mic_ctl,
            false,
            &mut hooks,
        )
        .await;
        assert!(!hooks.capturing);
        assert!(!mic_ctl.running());

        let t0 = Instant::now();
        let mut failed_at = Some(t0);
        assert!(
            mic_retry_due(
                &mut mic_ctl,
                &mut failed_at,
                false,
                t0 + Duration::from_secs(5)
            )
            .is_none()
        );
        assert!(failed_at.is_some());

        let acts = mic_retry_due(&mut mic_ctl, &mut failed_at, false, t0 + DEVICE_RETRY).unwrap();
        assert!(failed_at.is_none());
        let (err, synced) = drive_mic_actions(acts, &mut mic_ctl, false, &mut hooks).await;
        assert!(err.is_none());
        assert!(synced);
        assert!(hooks.capturing);
        assert!(mic_ctl.running());
    }

    fn test_sink() -> (
        Sink,
        std::sync::Arc<std::sync::Mutex<Vec<crate::voice::VoiceEvent>>>,
    ) {
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let l = log.clone();
        (
            std::sync::Arc::new(move |ev| l.lock().unwrap().push(ev)),
            log,
        )
    }

    #[tokio::test]
    async fn await_with_offline_ctl_processes_controls_and_cancels_on_leave() {
        use tokio::sync::{mpsc, oneshot};

        let (sink, events) = test_sink();
        let prefs = std::sync::Arc::new(std::sync::Mutex::new(MicPrefs::default()));
        let (ctl_tx, mut ctl_rx) = mpsc::unbounded_channel();
        let (done_tx, done_rx) = oneshot::channel::<u32>();

        let task = tokio::spawn({
            let sink = sink.clone();
            let prefs = prefs.clone();
            async move {
                await_with_offline_ctl(
                    async move { done_rx.await.unwrap() },
                    &mut ctl_rx,
                    &sink,
                    &prefs,
                )
                .await
            }
        });

        let (mute_tx, mute_rx) = oneshot::channel();
        ctl_tx.send(Ctl::Mute(true, mute_tx)).unwrap();
        mute_rx.await.unwrap().unwrap();

        let (deaf_tx, deaf_rx) = oneshot::channel();
        ctl_tx.send(Ctl::Deafen(true, deaf_tx)).unwrap();
        deaf_rx.await.unwrap().unwrap();

        ctl_tx.send(Ctl::Master(70)).unwrap();
        done_tx.send(42).unwrap();
        assert_eq!(task.await.unwrap(), Some(42));

        let p = crate::voice::prefs_get(&prefs);
        assert!(p.muted);
        assert!(p.deafen.on());
        assert_eq!(p.master, 70);
        {
            let evs = events.lock().unwrap();
            assert!(evs.iter().any(|e| matches!(
                e,
                crate::voice::VoiceEvent::Mic {
                    status: MicStatus::Muted,
                    muted: true,
                    ..
                }
            )));
            assert!(
                evs.iter()
                    .any(|e| matches!(e, crate::voice::VoiceEvent::Output { deafened: true, .. }))
            );
        }

        let (leave_tx, mut leave_rx) = mpsc::unbounded_channel();
        leave_tx.send(Ctl::Leave).unwrap();
        let res =
            await_with_offline_ctl(std::future::pending::<()>(), &mut leave_rx, &sink, &prefs)
                .await;
        assert_eq!(res, None);

        let (ready_ctl_tx, mut ready_ctl_rx) = mpsc::unbounded_channel();
        ready_ctl_tx.send(Ctl::Master(80)).unwrap();
        let ready_res =
            await_with_offline_ctl(std::future::ready(7u32), &mut ready_ctl_rx, &sink, &prefs)
                .await;
        assert_eq!(ready_res, Some(7));
        assert_eq!(crate::voice::prefs_get(&prefs).master, 80);
    }

    #[derive(Clone, Copy)]
    enum TestJoinEv {
        Other,
        Joined,
        Err(i32),
        ConnState(i32, i32),
    }

    fn classify_test_join_ev(ev: TestJoinEv) -> Option<JoinWait> {
        match ev {
            TestJoinEv::Joined => Some(JoinWait::Ready),
            TestJoinEv::Err(code) => Some(JoinWait::Failed(format!("Agora 错误 {code}"))),
            TestJoinEv::ConnState(5, reason) => {
                Some(JoinWait::Lost(format!("Agora 连接失败：{reason}")))
            }
            TestJoinEv::Other | TestJoinEv::ConnState(_, _) => None,
        }
    }

    #[tokio::test]
    async fn wait_for_join_processes_simultaneous_controls_and_leave() {
        use tokio::sync::{mpsc, oneshot};

        let (sink, events) = test_sink();
        let prefs = std::sync::Arc::new(std::sync::Mutex::new(MicPrefs::default()));
        let (ctl_tx, mut ctl_rx) = mpsc::unbounded_channel();
        let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();

        let task = tokio::spawn({
            let sink = sink.clone();
            let prefs = prefs.clone();
            async move {
                let res = wait_for_join(
                    &mut ev_rx,
                    Duration::from_secs(5),
                    &mut ctl_rx,
                    &sink,
                    &prefs,
                    classify_test_join_ev,
                )
                .await;
                (res, ctl_rx, ev_rx)
            }
        });

        ev_tx.send(TestJoinEv::Other).unwrap();
        let (deaf_tx, deaf_rx) = oneshot::channel();
        ctl_tx.send(Ctl::Deafen(true, deaf_tx)).unwrap();
        deaf_rx.await.unwrap().unwrap();

        let (mute_tx, mut mute_rx) = oneshot::channel();
        ctl_tx.send(Ctl::Master(55)).unwrap();
        ctl_tx.send(Ctl::Mute(true, mute_tx)).unwrap();
        ev_tx.send(TestJoinEv::Joined).unwrap();

        let (res, mut ctl_rx, mut ev_rx) = task.await.unwrap();
        assert_eq!(res, JoinWait::Ready);
        assert!(mute_rx.try_recv().unwrap().is_ok());
        let p = crate::voice::prefs_get(&prefs);
        assert!(p.muted);
        assert!(p.deafen.on());
        assert_eq!(p.master, 55);
        assert!(events.lock().unwrap().iter().any(|e| matches!(
            e,
            crate::voice::VoiceEvent::Mic {
                status: MicStatus::Muted,
                muted: true,
                ..
            }
        )));

        ctl_tx.send(Ctl::Leave).unwrap();
        ev_tx.send(TestJoinEv::Joined).unwrap();
        let leave_res = wait_for_join(
            &mut ev_rx,
            Duration::from_secs(5),
            &mut ctl_rx,
            &sink,
            &prefs,
            classify_test_join_ev,
        )
        .await;
        assert_eq!(leave_res, JoinWait::Left);
    }

    #[tokio::test]
    async fn wait_for_join_handles_timeout_close_error_and_failed_state() {
        use tokio::sync::mpsc;

        let (sink, _) = test_sink();
        let prefs = std::sync::Arc::new(std::sync::Mutex::new(MicPrefs::default()));
        let (_ctl_tx, mut ctl_rx) = mpsc::unbounded_channel();
        let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();

        ev_tx.send(TestJoinEv::ConnState(2, 0)).unwrap();
        let timed_out = wait_for_join(
            &mut ev_rx,
            Duration::from_millis(20),
            &mut ctl_rx,
            &sink,
            &prefs,
            classify_test_join_ev,
        )
        .await;
        assert_eq!(timed_out, JoinWait::Lost("加入 Agora 语音频道超时".into()));

        ev_tx.send(TestJoinEv::ConnState(5, 11)).unwrap();
        let state_failed = wait_for_join(
            &mut ev_rx,
            Duration::from_secs(5),
            &mut ctl_rx,
            &sink,
            &prefs,
            classify_test_join_ev,
        )
        .await;
        assert_eq!(state_failed, JoinWait::Lost("Agora 连接失败：11".into()));

        ev_tx.send(TestJoinEv::Err(17)).unwrap();
        let err_res = wait_for_join(
            &mut ev_rx,
            Duration::from_secs(5),
            &mut ctl_rx,
            &sink,
            &prefs,
            classify_test_join_ev,
        )
        .await;
        assert_eq!(err_res, JoinWait::Failed("Agora 错误 17".into()));

        drop(ev_tx);
        let closed = wait_for_join(
            &mut ev_rx,
            Duration::from_secs(5),
            &mut ctl_rx,
            &sink,
            &prefs,
            classify_test_join_ev,
        )
        .await;
        assert_eq!(closed, JoinWait::Lost("Agora 事件通道中断".into()));
    }

    #[cfg(windows)]
    #[test]
    fn classify_join_event_maps_joined_error_and_failed_state() {
        use crate::share::bridge::agora::VoiceEvent as AgoraEvent;

        assert_eq!(
            win::classify_join_event(&AgoraEvent::Joined(1)),
            Some(JoinWait::Ready)
        );
        assert_eq!(
            win::classify_join_event(&AgoraEvent::Error(17)),
            Some(JoinWait::Failed("Agora 错误 17".into()))
        );
        assert_eq!(
            win::classify_join_event(&AgoraEvent::ConnectionState {
                state: 5,
                reason: 9,
            }),
            Some(JoinWait::Lost("Agora 连接失败：9".into()))
        );
        assert_eq!(
            win::classify_join_event(&AgoraEvent::ConnectionState {
                state: 3,
                reason: 0,
            }),
            None
        );
        assert_eq!(win::classify_join_event(&AgoraEvent::UserJoined(7)), None);
    }

    #[test]
    fn should_exit_room_matches_non_server_ended_outcomes() {
        assert!(should_exit_room(&Outcome::End(EndReason::Left, None)));
        assert!(should_exit_room(&Outcome::End(
            EndReason::JoinFailed,
            Some("err".into()),
        )));
        assert!(should_exit_room(&Outcome::End(
            EndReason::Lost,
            Some("lost".into()),
        )));
        assert!(should_exit_room(&Outcome::End(EndReason::Exited, None)));
        assert!(should_exit_room(&Outcome::Lost(Lost {
            message: "lost".into(),
            urgent: false,
            stable: false,
        })));
        assert!(!should_exit_room(&Outcome::End(
            EndReason::Kicked,
            Some("kicked".into()),
        )));
        assert!(!should_exit_room(&Outcome::End(EndReason::Replaced, None)));
        assert!(!should_exit_room(&Outcome::End(
            EndReason::Password,
            Some("pw".into()),
        )));
        assert!(!should_exit_room(&Outcome::End(
            EndReason::Unauthorized,
            Some("unauth".into()),
        )));
    }

    #[tokio::test]
    async fn exit_room_timeout_completes_fast_and_bounds_slow_requests() {
        assert!(EXIT_ROOM_TIMEOUT < crate::voice::LEAVE_TIMEOUT);
        assert!(exit_room_timeout(std::future::ready(Ok::<(), &str>(()))).await);
        assert!(!exit_room_timeout(std::future::ready(Err::<(), &str>("boom"))).await);

        let t0 = Instant::now();
        let ok = exit_room_timeout(async {
            tokio::time::sleep(Duration::from_secs(5)).await;
            Ok::<(), &str>(())
        })
        .await;
        let took = t0.elapsed();
        assert!(!ok);
        assert!(
            took >= EXIT_ROOM_TIMEOUT.saturating_sub(Duration::from_millis(50)),
            "{took:?}"
        );
        assert!(took < crate::voice::LEAVE_TIMEOUT, "{took:?}");
    }

    #[test]
    fn drain_offline_ctl_drains_toggles_and_detects_leave_or_disconnect() {
        use tokio::sync::{mpsc, oneshot};

        let (sink, events) = test_sink();
        let prefs = std::sync::Arc::new(std::sync::Mutex::new(MicPrefs::default()));
        let (ctl_tx, mut ctl_rx) = mpsc::unbounded_channel();

        let (mute_tx, mut mute_rx) = oneshot::channel();
        let (deaf_tx, mut deaf_rx) = oneshot::channel();
        ctl_tx.send(Ctl::Mute(true, mute_tx)).unwrap();
        ctl_tx.send(Ctl::Deafen(true, deaf_tx)).unwrap();
        assert!(drain_offline_ctl(&mut ctl_rx, &sink, &prefs));
        assert!(mute_rx.try_recv().unwrap().is_ok());
        assert!(deaf_rx.try_recv().unwrap().is_ok());
        let p = crate::voice::prefs_get(&prefs);
        assert!(p.muted);
        assert!(p.deafen.on());
        assert!(!events.lock().unwrap().is_empty());

        let (unmute_tx, mut unmute_rx) = oneshot::channel();
        ctl_tx.send(Ctl::Mute(false, unmute_tx)).unwrap();
        ctl_tx.send(Ctl::Leave).unwrap();
        assert!(!drain_offline_ctl(&mut ctl_rx, &sink, &prefs));
        assert!(unmute_rx.try_recv().unwrap().is_ok());

        drop(ctl_tx);
        assert!(!drain_offline_ctl(&mut ctl_rx, &sink, &prefs));
    }

    #[test]
    fn connected_health_handles_disconnect_grace_recovery_and_failed() {
        let t0 = Instant::now();
        let w0 = SystemTime::now();
        let s = Duration::from_secs(1);
        let mut health = Health::default();
        assert!(check_voice_health(&mut health, t0, t0, w0).is_none());

        assert!(on_agora_connection_state(&mut health, 1, 0, t0, t0 + s).is_none());
        assert!(health.disconnected());
        assert!(check_voice_health(&mut health, t0, t0 + 3 * s, w0 + 3 * s).is_none());

        assert!(on_agora_connection_state(&mut health, 3, 0, t0, t0 + 4 * s).is_none());
        assert!(!health.disconnected());
        assert!(check_voice_health(&mut health, t0, t0 + 10 * s, w0 + 10 * s).is_none());

        assert!(on_agora_connection_state(&mut health, 4, 2, t0, t0 + 11 * s).is_none());
        assert!(health.disconnected());
        assert!(check_voice_health(&mut health, t0, t0 + 15 * s, w0 + 15 * s).is_none());

        let lost = check_voice_health(&mut health, t0, t0 + 16 * s, w0 + 16 * s).unwrap();
        assert_eq!(lost.message, Problem::Disconnected.message());
        assert!(!lost.urgent);
        assert!(!lost.stable);

        let failed =
            on_agora_connection_state(&mut health, 5, 9, t0, t0 + health::STABLE_AFTER).unwrap();
        assert_eq!(failed.message, "Agora 连接失败：9");
        assert!(!failed.urgent);
        assert!(failed.stable);
    }

    #[test]
    fn connected_health_handles_sleep_skew_and_wake() {
        let t0 = Instant::now();
        let w0 = SystemTime::now();
        let s = Duration::from_secs(1);

        let mut healthy = Health::default();
        assert!(check_voice_health(&mut healthy, t0, t0, w0).is_none());
        assert!(on_wake(&mut healthy, t0, t0 + 2 * s, w0 + 2 * s).is_none());

        assert!(on_agora_connection_state(&mut healthy, 4, 1, t0, t0 + 3 * s).is_none());
        let wake_down = on_wake(&mut healthy, t0, t0 + 4 * s, w0 + 4 * s).unwrap();
        assert!(wake_down.urgent);
        assert!(!wake_down.stable);
        assert_eq!(wake_down.message, "网络恢复后重新连接");

        let mut slept = Health::default();
        assert!(check_voice_health(&mut slept, t0, t0, w0).is_none());
        let tick_slept = check_voice_health(&mut slept, t0, t0 + 2 * s, w0 + 62 * s).unwrap();
        assert_eq!(tick_slept.message, Problem::Slept.message());
        assert!(tick_slept.urgent);
        assert!(!tick_slept.stable);

        let mut wake_slept_health = Health::default();
        assert!(check_voice_health(&mut wake_slept_health, t0, t0, w0).is_none());
        let wake_slept = on_wake(
            &mut wake_slept_health,
            t0,
            t0 + health::STABLE_AFTER + 2 * s,
            w0 + health::STABLE_AFTER + 62 * s,
        )
        .unwrap();
        assert_eq!(wake_slept.message, Problem::Slept.message());
        assert!(wake_slept.urgent);
        assert!(wake_slept.stable);
    }

    struct Resource(Arc<std::sync::atomic::AtomicBool>);

    impl Drop for Resource {
        fn drop(&mut self) {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    struct SlowDropResource {
        dropped: Arc<std::sync::atomic::AtomicBool>,
        entered: Option<oneshot::Sender<()>>,
        wait: std::sync::mpsc::Receiver<()>,
    }

    impl Drop for SlowDropResource {
        fn drop(&mut self) {
            if let Some(tx) = self.entered.take() {
                let _ = tx.send(());
            }
            let _ = self.wait.recv();
            self.dropped
                .store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn cancelled_voice_join_is_reaped_before_the_next_join() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let lane = Arc::new(VoiceNativeLane::new());
        let dropped = Arc::new(AtomicBool::new(false));
        let old = dropped.clone();
        let (entered, running) = oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let (sink, _) = test_sink();
        let prefs = Arc::new(Mutex::new(MicPrefs::default()));
        let (ctl_tx, mut ctl_rx) = mpsc::unbounded_channel();

        let first_lane = lane.clone();
        let first_task = tokio::spawn(async move {
            await_with_offline_ctl(
                first_lane.start(move || {
                    let _ = entered.send(());
                    wait.recv().unwrap();
                    Resource(old)
                }),
                &mut ctl_rx,
                &sink,
                &prefs,
            )
            .await
        });

        running.await.unwrap();
        ctl_tx.send(Ctl::Leave).unwrap();
        assert!(first_task.await.unwrap().is_none());

        let next_lane = lane.clone();
        let next_task = tokio::spawn(async move {
            next_lane
                .start(move || dropped.load(Ordering::SeqCst))
                .await
        });
        tokio::task::yield_now().await;
        release.send(()).unwrap();

        let next_res = tokio::time::timeout(Duration::from_secs(2), next_task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(next_res, Some(true));
    }

    #[tokio::test]
    async fn waiting_voice_join_can_be_cancelled_without_running() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let lane = Arc::new(VoiceNativeLane::new());
        let (entered, running) = oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let first_lane = lane.clone();
        let first = tokio::spawn(async move {
            first_lane
                .start(move || {
                    let _ = entered.send(());
                    wait.recv().unwrap();
                })
                .await
        });
        running.await.unwrap();

        let ran = Arc::new(AtomicBool::new(false));
        let called = ran.clone();
        let (sink, _) = test_sink();
        let prefs = Arc::new(Mutex::new(MicPrefs::default()));
        let (ctl_tx, mut ctl_rx) = mpsc::unbounded_channel();
        let mut second = std::pin::pin!(await_with_offline_ctl(
            lane.start(move || {
                called.store(true, Ordering::SeqCst);
            }),
            &mut ctl_rx,
            &sink,
            &prefs,
        ));
        assert!(
            tokio::time::timeout(Duration::from_millis(10), &mut second)
                .await
                .is_err()
        );
        ctl_tx.send(Ctl::Leave).unwrap();
        assert!(second.await.is_none());

        release.send(()).unwrap();
        assert_eq!(first.await.unwrap(), Some(()));
        assert_eq!(lane.start(|| ()).await, Some(()));
        assert!(!ran.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn retired_voice_drops_before_next_join_starts() {
        use std::sync::atomic::{AtomicBool, Ordering};

        let lane = VoiceNativeLane::new();
        let dropped = Arc::new(AtomicBool::new(false));
        let dropped_check = dropped.clone();
        let (entered_tx, entered_rx) = oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        let res = SlowDropResource {
            dropped: dropped.clone(),
            entered: Some(entered_tx),
            wait: release_rx,
        };

        assert!(!lane.retire_wait(res, Duration::from_millis(20)).await);
        entered_rx.await.unwrap();

        let mut next = std::pin::pin!(lane.start(move || dropped.load(Ordering::SeqCst)));
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut next)
                .await
                .is_err()
        );
        assert!(!dropped_check.load(Ordering::SeqCst));

        release_tx.send(()).unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), next)
                .await
                .unwrap(),
            Some(true)
        );
    }

    #[tokio::test]
    async fn teardown_with_stuck_devices_and_slow_exit_fits_leave_timeout() {
        let t0 = Instant::now();
        let exit_started = Arc::new(Mutex::new(None::<Duration>));
        let started_clone = exit_started.clone();

        teardown_resources(
            std::future::ready(()),
            Some(crate::audio::capture::Capture::stuck()),
            Some(crate::audio::output::Playback::stuck()),
            async move {
                *started_clone.lock().unwrap() = Some(t0.elapsed());
                let _ = exit_room_timeout(std::future::pending::<Result<(), &str>>()).await;
            },
        )
        .await;

        let took = t0.elapsed();
        let exit_at = exit_started.lock().unwrap().unwrap();
        assert!(exit_at < Duration::from_millis(100), "{exit_at:?}");
        assert!(took >= Duration::from_millis(1900), "{took:?}");
        assert!(took < crate::voice::LEAVE_TIMEOUT, "{took:?}");
    }
}
