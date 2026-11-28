use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tokio::sync::mpsc;

use super::OopzVoiceContext;
use super::ctl::{JoinWait, await_with_offline_ctl, exit_room_timeout, wait_for_join};
use super::lane::{VOICE_RETIRE_TIMEOUT, VoiceNativeLane};
use super::pcm::normalize_downlink_pcm;
use super::session::{ConnectedInit, run_connected};
use crate::audio::mixer::Mixer;
use crate::error::AppError;
use crate::oopz::api::parse_rtc_binding;
use crate::oopz::cache::CachedPerson;
use crate::share::bridge::agora::{Voice as AgoraVoice, VoiceEvent as AgoraEvent, VoiceSink};
use crate::voice::{
    Ctl, EndReason, Lost, MicPrefs, Outcome, Peer, Prefs, Sink, prefs_get, supervise,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) type UidByAuid = Arc<Mutex<HashMap<u32, String>>>;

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

pub(super) fn now_ms() -> i64 {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    i64::try_from(ms).unwrap_or(i64::MAX)
}

pub(super) fn val_str(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

static VOICE_NATIVE: OnceLock<VoiceNativeLane> = OnceLock::new();

pub(super) fn voice_native() -> &'static VoiceNativeLane {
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
            let person_type = val_str(p.get("personType"));
            let bot = p.get("isRobot").and_then(Value::as_bool).unwrap_or(false)
                || person_type.eq_ignore_ascii_case("ROBOT");
            let system = person_type.eq_ignore_ascii_case("SERVICE");
            if !uid.is_empty() {
                ctx.cache.remember_person(CachedPerson {
                    uid,
                    pid,
                    common_id: cid,
                    name,
                    avatar,
                    bot,
                    system,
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

pub(super) async fn resolve_remote_uid(
    ctx: &OopzVoiceContext,
    auid: u32,
) -> (String, String, String) {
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
            let person_type = val_str(item.get("personType"));
            let bot = item
                .get("isRobot")
                .and_then(Value::as_bool)
                .unwrap_or(false)
                || person_type.eq_ignore_ascii_case("ROBOT");
            let system = person_type.eq_ignore_ascii_case("SERVICE");
            if !uid.is_empty() {
                let person = CachedPerson {
                    uid: uid.clone(),
                    pid,
                    common_id: cid,
                    name: name.clone(),
                    avatar: avatar.clone(),
                    bot,
                    system,
                };
                ctx.cache.remember_person(person);
                return (uid, name, avatar);
            }
        }
    }
    (key.clone(), key, String::new())
}

pub(super) fn sync_mixer_prefs(mixer: &Mutex<Mixer>, p: &MicPrefs) {
    if let Ok(mut m) = mixer.lock() {
        m.set_volumes(&p.volumes);
        m.set_denoised(&p.denoised);
        m.set_master(p.master);
    }
}

pub(super) fn make_remote_peer(id: String, name: String, avatar: String) -> Peer {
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

pub(super) async fn exit_room(ctx: &OopzVoiceContext) {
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
            let pcm = normalize_downlink_pcm(samples, rate, channels);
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

fn val_i64(v: Option<&Value>) -> i64 {
    match v {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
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
    let disable_to = val_i64(entered.get("disableVoiceTo"));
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
        voice_native().start(move || AgoraVoice::join(&app_c, &room_c, &pid_c, &tok_c, sink_join)),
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
