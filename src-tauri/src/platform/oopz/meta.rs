use serde_json::{Value, json};

use super::super::MessageContext;
use super::parse::str_field;
use crate::error::{AppError, AppResult};
use crate::oopz::api::OopzApi;
use crate::oopz::cache::{CachedMessage, OopzCache};
use crate::oopz::gateway::resolve_dm_peer;

#[derive(Clone, Copy)]
pub(super) struct MetaNeed {
    pub(super) raw_ts: bool,
    pub(super) person: bool,
}

pub(super) struct ResolvedMessageMeta {
    pub(super) area: String,
    pub(super) channel: String,
    pub(super) raw_ts: String,
    pub(super) target_uid: String,
    pub(super) person: String,
}

pub(super) fn resolve_anchor(person: &str, self_uid: &str) -> String {
    if person.is_empty() {
        self_uid.to_owned()
    } else {
        person.to_owned()
    }
}

fn first_non_empty(primary: Option<&str>, fallback: Option<&str>) -> Option<String> {
    primary
        .filter(|s| !s.is_empty())
        .or_else(|| fallback.filter(|s| !s.is_empty()))
        .map(str::to_owned)
}

async fn fetch_message_meta_row(
    api: &OopzApi,
    cache: &OopzCache,
    is_dm: bool,
    self_uid: &str,
    msg_id: &str,
    meta: &mut ResolvedMessageMeta,
) {
    let area = if is_dm { "" } else { &meta.area };
    let Ok(hist) = api.messages_before(area, &meta.channel, 50, None).await else {
        return;
    };
    let Some(rows) = hist.get("messages").and_then(Value::as_array) else {
        return;
    };
    for r in rows {
        if str_field(r, "messageId") != msg_id {
            continue;
        }
        let fetched_ts = str_field(r, "timestamp");
        let fetched_person = str_field(r, "person");
        let fetched_target = str_field(r, "target");
        if meta.raw_ts.is_empty() {
            meta.raw_ts.clone_from(&fetched_ts);
        }
        if meta.person.is_empty() {
            meta.person.clone_from(&fetched_person);
        }
        if is_dm && meta.target_uid.is_empty() {
            meta.target_uid = resolve_dm_peer(&fetched_person, &fetched_target, self_uid);
        }
        cache.remember_message(
            msg_id,
            CachedMessage {
                area_id: meta.area.clone(),
                channel_id: meta.channel.clone(),
                raw_timestamp: if fetched_ts.is_empty() {
                    meta.raw_ts.clone()
                } else {
                    fetched_ts
                },
                person: if fetched_person.is_empty() {
                    meta.person.clone()
                } else {
                    fetched_person
                },
                is_dm,
                target_uid: meta.target_uid.clone(),
            },
        );
        break;
    }
}

pub(super) async fn resolve_message_meta(
    api: &OopzApi,
    cache: &OopzCache,
    msg_id: &str,
    ctx: &MessageContext,
    is_dm: bool,
    self_uid: &str,
    need: MetaNeed,
) -> AppResult<ResolvedMessageMeta> {
    let cached = cache.message_meta(msg_id);
    let cached_ref = cached.as_ref();
    let area = first_non_empty(
        ctx.guild_id.as_deref(),
        cached_ref.map(|c| c.area_id.as_str()),
    )
    .or_else(|| {
        ctx.channel_id
            .as_deref()
            .and_then(|c| cache.area_of_channel(c))
    })
    .unwrap_or_default();
    let channel = first_non_empty(
        ctx.channel_id.as_deref(),
        cached_ref.map(|c| c.channel_id.as_str()),
    )
    .ok_or_else(|| AppError::Other("缺少 OOPZ 消息所属频道".into()))?;
    if !is_dm && area.is_empty() {
        return Err(AppError::Other("缺少 OOPZ 消息所属域".into()));
    }
    let raw_ts = first_non_empty(
        ctx.raw_timestamp.as_deref(),
        cached_ref.map(|c| c.raw_timestamp.as_str()),
    )
    .unwrap_or_default();
    let target_uid = first_non_empty(
        ctx.target_id.as_deref(),
        cached_ref.map(|c| c.target_uid.as_str()),
    )
    .or_else(|| is_dm.then(|| cache.dm_target(&channel)).flatten())
    .unwrap_or_default();
    let person = first_non_empty(
        ctx.anchor_id.as_deref(),
        cached_ref.map(|c| c.person.as_str()),
    )
    .unwrap_or_default();
    let mut meta = ResolvedMessageMeta {
        area,
        channel,
        raw_ts,
        target_uid,
        person,
    };
    let missing_ts = need.raw_ts && meta.raw_ts.is_empty();
    let missing_person = need.person && meta.person.is_empty();
    let missing_dm_peer = is_dm && meta.target_uid.is_empty();
    if missing_ts || missing_person || missing_dm_peer {
        fetch_message_meta_row(api, cache, is_dm, self_uid, msg_id, &mut meta).await;
    }
    Ok(meta)
}

pub(super) fn build_oopz_attachment(cache: &OopzCache, content: &str) -> (String, Vec<Value>) {
    if let Some(asset) = cache.upload_by_url(content) {
        let w = asset.width.unwrap_or(0);
        let h = asset.height.unwrap_or(0);
        let file_key = asset.file_key.unwrap_or_default();
        let att = json!({
            "fileKey": file_key,
            "url": asset.url,
            "width": w,
            "height": h,
            "fileSize": asset.file_size.unwrap_or(0),
            "hash": asset.hash.unwrap_or_default(),
            "animated": asset.animated.unwrap_or(false),
            "displayName": asset.display_name.unwrap_or_default(),
            "attachmentType": "IMAGE"
        });
        let text = if !file_key.is_empty() && w > 0 && h > 0 {
            format!("![IMAGEw{w}h{h}]({file_key})")
        } else {
            content.to_owned()
        };
        return (text, vec![att]);
    }
    (content.to_owned(), Vec::new())
}
