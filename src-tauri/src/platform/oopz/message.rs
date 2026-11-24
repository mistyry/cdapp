use std::sync::Mutex;

use serde_json::{Value, json};

use super::super::{Asset, History, MessageContext, MessageLocation, UploadProgress};
use super::guild::resolve_area_id;
use super::hydrate::{
    MetaNeed, build_oopz_attachment, hydrate_message_rows, resolve_anchor, resolve_message_meta,
};
use super::parse::str_field;
use crate::commands::{AppState, expire_oopz, lock, oopz_api_and_cache, with_oopz};
use crate::error::{AppError, AppResult};
use crate::oopz::cache::CachedMessage;
use crate::oopz::gateway::timestamp_to_ms;

pub(super) async fn messages(
    state: &Mutex<AppState>,
    channel_id: &str,
    before: Option<&str>,
    guild_id: Option<&str>,
) -> AppResult<History> {
    let area_id = resolve_area_id(state, channel_id, guild_id).await?;
    let cid = channel_id.to_owned();
    let before = before.map(str::to_owned);
    let area = area_id.clone();
    let (api, cache, self_uid, data) = with_oopz(state, move |api, cache, cred| async move {
        let data = api
            .messages_before(&area, &cid, 50, before.as_deref())
            .await?;
        Ok((api, cache, cred.uid, data))
    })
    .await?;
    let items =
        hydrate_message_rows(&api, &cache, &area_id, channel_id, false, &self_uid, &data).await;
    let end = items.len() < 50;
    Ok(History { items, end })
}

pub(super) async fn messages_after(
    state: &Mutex<AppState>,
    channel_id: &str,
    after: &str,
    guild_id: Option<&str>,
) -> AppResult<History> {
    let history = messages(state, channel_id, None, guild_id).await?;
    let after_pos = history
        .items
        .iter()
        .position(|m| str_field(m, "id") == after);
    let items = if let Some(pos) = after_pos {
        history.items.into_iter().skip(pos + 1).collect()
    } else {
        Vec::new()
    };
    Ok(History { items, end: true })
}

pub(super) fn locate_message(state: &Mutex<AppState>) -> AppResult<Option<MessageLocation>> {
    lock(state)?.oopz.as_ref().ok_or(AppError::NotLoggedIn)?;
    Ok(None)
}

pub(super) async fn send_message(
    state: &Mutex<AppState>,
    channel_id: &str,
    kind: u8,
    content: &str,
    quote: Option<&str>,
    guild_id: Option<&str>,
) -> AppResult<Value> {
    let area_id = resolve_area_id(state, channel_id, guild_id).await?;
    if !matches!(kind, 1 | 2 | 9) {
        return Err(AppError::Other("OOPZ 仅支持发送文字与图片".into()));
    }
    let (api, cache, cred) = oopz_api_and_cache(state)?;
    let is_voice = cache.is_voice_channel(channel_id);
    let (msg_content, atts) = if kind == 2 {
        build_oopz_attachment(&cache, content)
    } else {
        (content.to_owned(), Vec::new())
    };
    let res = api
        .send_gim_message(&area_id, channel_id, is_voice, &msg_content, quote, &atts)
        .await;
    if matches!(res, Err(AppError::Unauthorized(_))) {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    let data = res?;
    let msg_id = str_field(&data, "messageId");
    let raw_ts = str_field(&data, "timestamp");
    cache.remember_message(
        &msg_id,
        CachedMessage {
            area_id: area_id.clone(),
            channel_id: channel_id.to_owned(),
            raw_timestamp: raw_ts.clone(),
            person: cred.uid,
            is_dm: false,
            target_uid: String::new(),
        },
    );
    let ts_ms = timestamp_to_ms(&raw_ts);
    Ok(json!({
        "id": msg_id,
        "msg_id": msg_id,
        "msg_timestamp": ts_ms,
        "raw_timestamp": raw_ts,
        "channel_id": channel_id,
        "guild_id": area_id,
        "platform": "oopz"
    }))
}

pub(super) async fn update_message(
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
        false,
        &cred.uid,
        MetaNeed {
            raw_ts: true,
            person: false,
        },
    )
    .await?;
    let is_voice = cache.is_voice_channel(&meta.channel);
    let res = api
        .edit_gim_message(
            &meta.area,
            &meta.channel,
            msg_id,
            &meta.raw_ts,
            content,
            is_voice,
        )
        .await;
    if matches!(res, Err(AppError::Unauthorized(_))) {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    res?;
    Ok(())
}

pub(super) async fn delete_message(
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
        false,
        &cred.uid,
        MetaNeed {
            raw_ts: true,
            person: false,
        },
    )
    .await?;
    let is_voice = cache.is_voice_channel(&meta.channel);
    let res = api
        .recall_gim(&meta.area, &meta.channel, msg_id, &meta.raw_ts, is_voice)
        .await;
    if matches!(res, Err(AppError::Unauthorized(_))) {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    res?;
    Ok(())
}

pub(super) async fn reaction(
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
        false,
        &cred.uid,
        MetaNeed {
            raw_ts: false,
            person: true,
        },
    )
    .await?;
    let is_voice = cache.is_voice_channel(&meta.channel);
    let anchor = resolve_anchor(&meta.person, &cred.uid);
    let res = api
        .gim_reaction(
            &meta.area,
            &meta.channel,
            msg_id,
            emoji,
            &anchor,
            add,
            is_voice,
        )
        .await;
    if matches!(res, Err(AppError::Unauthorized(_))) {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    res?;
    Ok(())
}

pub(super) async fn mark_read(
    state: &Mutex<AppState>,
    channel_id: &str,
    msg_id: &str,
    guild_id: Option<&str>,
) -> AppResult<Value> {
    let area_id = resolve_area_id(state, channel_id, guild_id).await?;
    let cid = channel_id.to_owned();
    let mid = msg_id.to_owned();
    with_oopz(state, move |api, _, cred| async move {
        api.save_read_status(&area_id, &cid, &cred.uid, &mid).await
    })
    .await
}

pub(super) async fn upload(
    state: &Mutex<AppState>,
    name: String,
    bytes: Vec<u8>,
    progress: UploadProgress,
) -> AppResult<Asset> {
    let (api, cache, cred) = oopz_api_and_cache(state)?;
    let res = api.upload_cos_image(name, bytes, progress).await;
    if matches!(res, Err(AppError::Unauthorized(_))) {
        expire_oopz(state, &cred.uid, &cred.signature);
    }
    let asset = res?;
    cache.remember_upload(asset.clone());
    Ok(asset)
}
