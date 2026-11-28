use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use serde_json::{Value, json};

use super::super::{DmChat, DmPage, DmSent, DmUser, History, MessageContext};
use super::hydrate::{
    MetaNeed, build_oopz_attachment, hydrate_message_rows, resolve_anchor, resolve_message_meta,
};
use super::parse::{build_person_map, cache_person_map, int_field, parse_person_flags, str_field};
use crate::commands::{AppState, expire_oopz, oopz_api_and_cache, with_oopz};
use crate::error::{AppError, AppResult};
use crate::oopz::api::OopzApi;
use crate::oopz::cache::{CachedMessage, CachedPerson, OopzCache};
use crate::oopz::gateway::{
    extract_oopz_mention_uids, parse_oopz_image_markers, parse_oopz_sticker_markers,
    render_oopz_preview_text, timestamp_to_ms,
};

fn att_type_upper(att: &Value) -> String {
    let t = str_field(att, "attachmentType");
    if t.is_empty() {
        str_field(att, "type")
    } else {
        t
    }
    .to_ascii_uppercase()
}

pub(super) fn format_dm_preview(msg: &Value, cache: &OopzCache) -> String {
    let raw_type = str_field(msg, "type").to_ascii_uppercase();
    let raw_text = msg
        .get("content")
        .and_then(Value::as_str)
        .or_else(|| msg.get("text").and_then(Value::as_str))
        .unwrap_or_default();
    let atts = msg
        .get("attachments")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let first_att_type = atts.first().map(att_type_upper).unwrap_or_default();
    if raw_type == "STICKER"
        || (raw_text.trim().is_empty() && atts.len() == 1 && first_att_type == "STICKER")
        || parse_oopz_sticker_markers(raw_text).1
    {
        return "[贴纸]".into();
    }
    if raw_text.trim().is_empty() {
        let kind = if matches!(raw_type.as_str(), "IMAGE" | "VIDEO" | "FILE" | "AUDIO") {
            raw_type.as_str()
        } else {
            first_att_type.as_str()
        };
        return match kind {
            "IMAGE" => "[图片]".into(),
            "VIDEO" => "[视频]".into(),
            "FILE" => "[文件]".into(),
            "AUDIO" => "[语音]".into(),
            _ if msg.get("rawImage").is_some_and(Value::is_object) => "[图片]".into(),
            _ => String::new(),
        };
    }
    if parse_oopz_image_markers(raw_text).1 {
        return "[图片]".into();
    }
    let has_img_att = raw_type == "IMAGE"
        || msg.get("rawImage").is_some_and(Value::is_object)
        || atts.iter().any(|a| att_type_upper(a) == "IMAGE");
    let rendered = render_oopz_preview_text(raw_text, |uid| cache.person(uid).map(|p| p.name));
    if has_img_att && parse_oopz_image_markers(raw_text).0.is_empty() {
        if rendered.is_empty() {
            "[图片]".into()
        } else {
            format!("[图片] {rendered}")
        }
    } else {
        rendered
    }
}

pub(super) async fn conversations(state: &Mutex<AppState>) -> AppResult<Value> {
    let page = dm_chats(state).await?;
    let list: Vec<Value> = page
        .items
        .into_iter()
        .filter(|c| c.unread > 0)
        .map(|c| {
            json!({
                "code": c.code,
                "user_id": c.target.id,
                "unread": c.unread,
                "last_read_time": c.read_at,
                "latest_msg_time": c.latest_at
            })
        })
        .collect();
    Ok(Value::Array(list))
}

pub(super) async fn fetch_oopz_dm_chats(api: &OopzApi, cache: &OopzCache) -> AppResult<DmPage> {
    let data = api.dm_sessions().await?;
    let rows = data
        .get("sessions")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let mut seen_uids = HashSet::new();
    let mut missing_uids = Vec::new();
    for r in rows {
        let uid = str_field(r, "uid");
        if !uid.is_empty() && cache.person(&uid).is_none() && seen_uids.insert(uid.clone()) {
            missing_uids.push(uid);
        }
        if let Some(msg) = r.get("message") {
            let text = msg
                .get("content")
                .and_then(Value::as_str)
                .or_else(|| msg.get("text").and_then(Value::as_str))
                .unwrap_or_default();
            for m_uid in extract_oopz_mention_uids(text) {
                if cache.person(&m_uid).is_none() && seen_uids.insert(m_uid.clone()) {
                    missing_uids.push(m_uid);
                }
            }
        }
    }
    if !missing_uids.is_empty()
        && let Ok(p) = api.person_infos(&missing_uids).await
    {
        let map = build_person_map(Some(p));
        cache_person_map(cache, &map, &HashMap::new());
    }
    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let code = str_field(row, "sessionId");
        let uid = str_field(row, "uid");
        if code.is_empty() || uid.is_empty() {
            continue;
        }
        cache.remember_dm_target(&code, &uid);
        let person = cache.person(&uid);
        let msg = row.get("message").unwrap_or(&Value::Null);
        let latest_at = int_field(row, "lastTime").unwrap_or(0);
        let unread = int_field(row, "unReadCount")
            .and_then(|n| u64::try_from(n).ok())
            .unwrap_or(0);
        let preview = format_dm_preview(msg, cache);
        let username = person
            .as_ref()
            .map(|p| p.name.as_str())
            .filter(|s| !s.is_empty())
            .map_or_else(|| uid.chars().take(8).collect(), str::to_owned);
        let (nickname, identify_num, avatar, bot, system) = match person {
            Some(p) => (p.name, p.pid, p.avatar, p.bot, p.system),
            None => (String::new(), String::new(), String::new(), false, false),
        };
        items.push(DmChat {
            code,
            target: DmUser {
                id: uid,
                username,
                nickname,
                identify_num,
                avatar,
                online: true,
                mobile_online: false,
                bot,
                system,
            },
            preview,
            latest_at,
            read_at: 0,
            unread,
        });
    }
    items.sort_by_key(|c| std::cmp::Reverse(c.latest_at));
    let total = u64::try_from(items.len()).unwrap_or(0);
    Ok(DmPage {
        items,
        page: 1,
        page_total: 1,
        total,
    })
}

pub(super) async fn dm_chats(state: &Mutex<AppState>) -> AppResult<DmPage> {
    let (api, cache, cred) = oopz_api_and_cache(state)?;
    let res = fetch_oopz_dm_chats(&api, &cache).await;
    if matches!(res, Err(AppError::Unauthorized(_))) {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    res
}

pub(super) async fn open_oopz_dm(
    api: &OopzApi,
    cache: &OopzCache,
    user_id: &str,
) -> AppResult<DmChat> {
    let data = api.open_dm(user_id).await?;
    let code = str_field(&data, "sessionId");
    if code.is_empty() {
        return Err(AppError::Format("创建 OOPZ 私信会话缺少 sessionId".into()));
    }
    let peer_uid = {
        let u = str_field(&data, "uid");
        if u.is_empty() { user_id.to_owned() } else { u }
    };
    cache.remember_dm_target(&code, &peer_uid);
    let name = str_field(&data, "name");
    let avatar = str_field(&data, "avatar");
    let pid = str_field(&data, "pid");
    let (raw_bot, raw_system) = parse_person_flags(&data);
    if !name.is_empty() {
        cache.remember_person(CachedPerson {
            uid: peer_uid.clone(),
            pid: pid.clone(),
            common_id: pid.clone(),
            name: name.clone(),
            avatar: avatar.clone(),
            bot: raw_bot,
            system: raw_system,
        });
    } else if raw_bot || raw_system {
        cache.remember_person_missing(CachedPerson {
            uid: peer_uid.clone(),
            pid: pid.clone(),
            common_id: pid.clone(),
            name: String::new(),
            avatar: avatar.clone(),
            bot: raw_bot,
            system: raw_system,
        });
    }
    let cached = cache.person(&peer_uid);
    let bot = raw_bot || cached.as_ref().is_some_and(|p| p.bot);
    let system = raw_system || cached.as_ref().is_some_and(|p| p.system);
    Ok(DmChat {
        code,
        target: DmUser {
            id: peer_uid.clone(),
            username: if name.is_empty() {
                cached
                    .as_ref()
                    .map(|p| p.name.as_str())
                    .filter(|s| !s.is_empty())
                    .map_or_else(|| peer_uid.chars().take(8).collect(), str::to_owned)
            } else {
                name.clone()
            },
            nickname: name,
            identify_num: if pid.is_empty() {
                cached.as_ref().map(|p| p.pid.clone()).unwrap_or_default()
            } else {
                pid
            },
            avatar: if avatar.is_empty() {
                cached.map(|p| p.avatar).unwrap_or_default()
            } else {
                avatar
            },
            online: true,
            mobile_online: false,
            bot,
            system,
        },
        preview: String::new(),
        latest_at: 0,
        read_at: 0,
        unread: 0,
    })
}

pub(super) async fn open_dm(state: &Mutex<AppState>, user_id: &str) -> AppResult<DmChat> {
    let (api, cache, cred) = oopz_api_and_cache(state)?;
    let res = open_oopz_dm(&api, &cache, user_id).await;
    if matches!(res, Err(AppError::Unauthorized(_))) {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    res
}

pub(super) async fn dm_messages(
    state: &Mutex<AppState>,
    chat_code: &str,
    before: Option<&str>,
) -> AppResult<History> {
    let code = chat_code.to_owned();
    let before = before.map(str::to_owned);
    let (api, cache, self_uid, data) = with_oopz(state, move |api, cache, cred| async move {
        let data = api
            .messages_before("", &code, 50, before.as_deref())
            .await?;
        Ok((api, cache, cred.uid, data))
    })
    .await?;
    let items = hydrate_message_rows(&api, &cache, "", chat_code, true, &self_uid, &data).await;
    let end = items.len() < 50;
    Ok(History { items, end })
}

pub(super) async fn mark_dm_read(
    state: &Mutex<AppState>,
    chat_code: &str,
    msg_id: &str,
) -> AppResult<()> {
    let code = chat_code.to_owned();
    let mid = msg_id.to_owned();
    with_oopz(state, move |api, _, cred| async move {
        api.save_read_status("", &code, &cred.uid, &mid).await?;
        Ok(())
    })
    .await
}

pub(super) async fn send_direct(
    state: &Mutex<AppState>,
    user_id: &str,
    kind: u8,
    content: &str,
    quote: Option<&str>,
    chat_code: Option<&str>,
) -> AppResult<DmSent> {
    if !matches!(kind, 1 | 2 | 9) {
        return Err(AppError::Other("OOPZ 仅支持发送文字与图片".into()));
    }
    let session_id = if let Some(c) = chat_code.filter(|s| !s.is_empty()) {
        c.to_owned()
    } else {
        open_dm(state, user_id).await?.code
    };
    let (api, cache, cred) = oopz_api_and_cache(state)?;
    cache.remember_dm_target(&session_id, user_id);
    let (msg_content, atts) = if kind == 2 {
        build_oopz_attachment(&cache, content)
    } else {
        (content.to_owned(), Vec::new())
    };
    let res = api
        .send_im_message(&session_id, user_id, &msg_content, quote, &atts)
        .await;
    if matches!(res, Err(AppError::Unauthorized(_))) {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    let data = res?;
    let id = str_field(&data, "messageId");
    let raw_ts = str_field(&data, "timestamp");
    cache.remember_message(
        &id,
        CachedMessage {
            area_id: String::new(),
            channel_id: session_id.clone(),
            raw_timestamp: raw_ts.clone(),
            person: cred.uid,
            is_dm: true,
            target_uid: user_id.to_owned(),
        },
    );
    Ok(DmSent {
        id,
        code: session_id,
        create_at: timestamp_to_ms(&raw_ts),
        raw_timestamp: raw_ts,
    })
}

pub(super) async fn update_dm_message(
    state: &Mutex<AppState>,
    msg_id: &str,
    content: &str,
    ctx: &MessageContext,
) -> AppResult<()> {
    let (api, cache, cred) = oopz_api_and_cache(state)?;
    let meta = resolve_message_meta(
        &api,
        &cache,
        msg_id,
        ctx,
        true,
        &cred.uid,
        MetaNeed {
            raw_ts: true,
            person: false,
        },
    )
    .await?;
    let res = api
        .edit_im_message(
            &meta.channel,
            &meta.target_uid,
            msg_id,
            &meta.raw_ts,
            content,
        )
        .await;
    if matches!(res, Err(AppError::Unauthorized(_))) {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    res?;
    Ok(())
}

pub(super) async fn delete_dm_message(
    state: &Mutex<AppState>,
    msg_id: &str,
    ctx: &MessageContext,
) -> AppResult<()> {
    let (api, cache, cred) = oopz_api_and_cache(state)?;
    let meta = resolve_message_meta(
        &api,
        &cache,
        msg_id,
        ctx,
        true,
        &cred.uid,
        MetaNeed {
            raw_ts: true,
            person: false,
        },
    )
    .await?;
    let res = api
        .recall_im(&meta.channel, &meta.target_uid, msg_id, &meta.raw_ts)
        .await;
    if matches!(res, Err(AppError::Unauthorized(_))) {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    res?;
    Ok(())
}

pub(super) async fn dm_reaction(
    state: &Mutex<AppState>,
    msg_id: &str,
    emoji: &str,
    add: bool,
    ctx: &MessageContext,
) -> AppResult<()> {
    let (api, cache, cred) = oopz_api_and_cache(state)?;
    let meta = resolve_message_meta(
        &api,
        &cache,
        msg_id,
        ctx,
        true,
        &cred.uid,
        MetaNeed {
            raw_ts: false,
            person: true,
        },
    )
    .await?;
    let anchor = resolve_anchor(&meta.person, &cred.uid);
    let res = api
        .im_reaction(&meta.channel, &meta.target_uid, &anchor, msg_id, emoji, add)
        .await;
    if matches!(res, Err(AppError::Unauthorized(_))) {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    res?;
    Ok(())
}
