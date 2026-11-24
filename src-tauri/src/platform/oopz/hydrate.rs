use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

use super::super::MessageContext;
use super::parse::{
    bool_field, build_nickname_map, build_person_map, cache_person_map, int_field, str_field,
};
use crate::error::{AppError, AppResult};
use crate::oopz::api::OopzApi;
use crate::oopz::cache::{CachedMessage, OopzCache};
use crate::oopz::gateway::{is_oopz_image_message, normalize_oopz_message, resolve_dm_peer};

fn build_reaction_map(raw: &Value) -> HashMap<String, Vec<Value>> {
    let mut map = HashMap::new();
    let Some(arr) = raw.as_array() else {
        return map;
    };
    for entry in arr {
        let msg_id = str_field(entry, "messageId");
        if msg_id.is_empty() {
            continue;
        }
        let mut items = Vec::new();
        if let Some(emojis) = entry.get("emojis").and_then(Value::as_array) {
            for e in emojis {
                let id = str_field(e, "emoji");
                let count = int_field(e, "personCount").unwrap_or(0);
                if id.is_empty() || count <= 0 {
                    continue;
                }
                items.push(json!({
                    "emoji": { "id": id, "name": id },
                    "count": count,
                    "me": bool_field(e, "me")
                }));
            }
        }
        map.insert(msg_id, items);
    }
    map
}

fn attach_detail_map(raw: &Value) -> HashMap<String, Value> {
    let mut map = HashMap::new();
    for key in ["images", "videos", "files"] {
        let Some(arr) = raw.get(key).and_then(Value::as_array) else {
            continue;
        };
        for item in arr {
            let msg_id = str_field(item, "messageId");
            if msg_id.is_empty() {
                continue;
            }
            let inner = item
                .get("rawImage")
                .or_else(|| item.get("rawVideo"))
                .or_else(|| item.get("file"));
            if let Some(att) = inner.filter(|v| v.is_object()) {
                map.insert(msg_id, att.clone());
            }
        }
    }
    map
}

#[derive(Clone, Copy)]
struct MessageScope<'a> {
    area_id: &'a str,
    channel_id: &'a str,
    is_dm: bool,
    self_uid: &'a str,
}

fn enrich_raw_messages(
    rows: &[Value],
    refs: &HashMap<String, Value>,
    details: &HashMap<String, Value>,
    reactions: &HashMap<String, Vec<Value>>,
    scope: MessageScope<'_>,
    cache: &OopzCache,
) -> Vec<Value> {
    let mut items = Vec::with_capacity(rows.len());
    for row in rows {
        let mut raw = row.clone();
        if let Some(obj) = raw.as_object_mut() {
            if !scope.area_id.is_empty() && str_field(row, "area").is_empty() {
                obj.insert("area".into(), Value::String(scope.area_id.to_owned()));
            }
            if !scope.channel_id.is_empty() && str_field(row, "channel").is_empty() {
                obj.insert("channel".into(), Value::String(scope.channel_id.to_owned()));
            }
            if !obj.get("referenceMessage").is_some_and(Value::is_object) {
                let ref_id = str_field(row, "referenceMessageId");
                if let Some(ref_val) = refs.get(&ref_id) {
                    obj.insert("referenceMessage".into(), ref_val.clone());
                }
            }
            let msg_id = str_field(row, "messageId");
            let empty_atts = obj
                .get("attachments")
                .and_then(Value::as_array)
                .is_none_or(Vec::is_empty);
            if empty_atts && let Some(att) = details.get(&msg_id) {
                obj.insert("attachments".into(), Value::Array(vec![att.clone()]));
            }
        }
        if let Some(mut msg) = normalize_oopz_message(&raw, scope.is_dm, scope.self_uid, cache) {
            let msg_id = str_field(row, "messageId");
            if let Some(r_list) = reactions.get(&msg_id)
                && let Some(obj) = msg.as_object_mut()
            {
                obj.insert("reactions".into(), Value::Array(r_list.clone()));
            }
            items.push(msg);
        }
    }
    items.sort_by_key(|m| int_field(m, "create_at").unwrap_or(0));
    items
}

pub(super) async fn hydrate_message_rows(
    api: &OopzApi,
    cache: &OopzCache,
    area_id: &str,
    channel_id: &str,
    is_dm: bool,
    self_uid: &str,
    data: &Value,
) -> Vec<Value> {
    let rows = data
        .get("messages")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    if rows.is_empty() {
        return Vec::new();
    }
    let mut missing_uids = Vec::new();
    let mut seen_uids = HashSet::new();
    let mut msg_ids = Vec::new();
    let mut media_reqs: Vec<(&str, &str)> = Vec::new();
    for r in rows {
        for key in ["person", "target"] {
            let uid = str_field(r, key);
            if !uid.is_empty() && cache.person(&uid).is_none() && seen_uids.insert(uid.clone()) {
                missing_uids.push(uid);
            }
        }
        if let Some(id) = r
            .get("messageId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            msg_ids.push(id);
            let kind = r.get("type").and_then(Value::as_str).unwrap_or("");
            let has_atts = r
                .get("attachments")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty());
            if !has_atts {
                if matches!(kind, "IMAGE" | "VIDEO" | "FILE") {
                    media_reqs.push((id, kind));
                } else if is_oopz_image_message(r) {
                    media_reqs.push((id, "IMAGE"));
                }
            }
        }
    }
    if !missing_uids.is_empty() {
        let (p_res, n_res) = tokio::join!(api.person_infos(&missing_uids), async {
            if area_id.is_empty() {
                Ok(Value::Null)
            } else {
                api.user_area_nicknames(area_id, &missing_uids).await
            }
        });
        let persons = build_person_map(p_res.ok());
        let nicks = build_nickname_map(n_res.ok());
        cache_person_map(cache, &persons, &nicks);
    }
    let (react_res, fetched_media) = tokio::join!(
        api.message_reactions(is_dm, &msg_ids),
        api.message_details(is_dm, &media_reqs)
    );
    let reactions = react_res
        .ok()
        .map(|v| build_reaction_map(&v))
        .unwrap_or_default();
    let details = fetched_media
        .ok()
        .map(|v| attach_detail_map(&v))
        .unwrap_or_default();
    let mut refs = HashMap::new();
    if let Some(ref_arr) = data.get("referenceMessages").and_then(Value::as_array) {
        for r in ref_arr {
            let id = str_field(r, "messageId");
            if !id.is_empty() {
                refs.insert(id, r.clone());
            }
        }
    }
    enrich_raw_messages(
        rows,
        &refs,
        &details,
        &reactions,
        MessageScope {
            area_id,
            channel_id,
            is_dm,
            self_uid,
        },
        cache,
    )
}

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
