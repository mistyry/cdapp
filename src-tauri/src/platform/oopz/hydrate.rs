use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

pub(super) use super::meta::{
    MetaNeed, build_oopz_attachment, resolve_anchor, resolve_message_meta,
};
use super::parse::{
    bool_field, build_nickname_map, build_person_map, cache_person_map, int_field, str_field,
};
use crate::oopz::api::{OopzApi, parse_official_stickers};
use crate::oopz::cache::OopzCache;
use crate::oopz::gateway::{
    extract_oopz_mention_uids, is_oopz_image_message, normalize_oopz_message,
    parse_oopz_image_markers, parse_oopz_sticker_markers,
};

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

fn attach_detail_map(raw: &Value) -> HashMap<String, Vec<Value>> {
    let mut map: HashMap<String, Vec<Value>> = HashMap::new();
    for (key, default_type) in [
        ("images", "IMAGE"),
        ("videos", "VIDEO"),
        ("files", "FILE"),
        ("audios", "AUDIO"),
        ("stickers", "STICKER"),
    ] {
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
                .or_else(|| item.get("file"))
                .or_else(|| item.get("rawAudio"))
                .or_else(|| item.get("audio"))
                .or_else(|| item.get("rawSticker"))
                .or_else(|| item.get("sticker"))
                .filter(|v| v.is_object())
                .or_else(|| {
                    (item.is_object()
                        && (!str_field(item, "url").is_empty()
                            || !str_field(item, "fileKey").is_empty()))
                    .then_some(item)
                });
            if let Some(att) = inner {
                let mut cloned = att.clone();
                if let Some(obj) = cloned.as_object_mut()
                    && str_field(att, "attachmentType").is_empty()
                    && str_field(att, "type").is_empty()
                {
                    obj.insert(
                        "attachmentType".into(),
                        Value::String(default_type.to_owned()),
                    );
                }
                map.entry(msg_id).or_default().push(cloned);
            }
        }
    }
    map
}

fn att_kind_upper(att: &Value) -> String {
    let t = str_field(att, "attachmentType");
    if t.is_empty() {
        str_field(att, "type")
    } else {
        t
    }
    .to_ascii_uppercase()
}

fn merge_attachments(existing: &mut Vec<Value>, incoming: &[Value]) {
    for att in incoming {
        let key = str_field(att, "fileKey");
        let url = str_field(att, "url");
        if !key.is_empty() {
            if let Some(slot) = existing.iter_mut().find(|e| str_field(e, "fileKey") == key) {
                if str_field(slot, "url").is_empty() && !url.is_empty() {
                    *slot = att.clone();
                }
                continue;
            }
        } else if !url.is_empty() {
            if existing.iter().any(|e| str_field(e, "url") == url) {
                continue;
            }
            let incoming_kind = att_kind_upper(att);
            if let Some(slot) = existing.iter_mut().find(|e| {
                str_field(e, "url").is_empty()
                    && str_field(e, "fileKey").is_empty()
                    && (incoming_kind.is_empty()
                        || att_kind_upper(e).is_empty()
                        || att_kind_upper(e) == incoming_kind)
            }) {
                *slot = att.clone();
                continue;
            }
        }
        existing.push(att.clone());
    }
}

fn row_content(row: &Value) -> &str {
    row.get("content")
        .and_then(Value::as_str)
        .or_else(|| row.get("text").and_then(Value::as_str))
        .unwrap_or_default()
}

fn collect_row_uids(
    row: &Value,
    cache: &OopzCache,
    seen_uids: &mut HashSet<String>,
    missing_uids: &mut Vec<String>,
) {
    for key in ["person", "target"] {
        let uid = str_field(row, key);
        if !uid.is_empty() && cache.person(&uid).is_none() && seen_uids.insert(uid.clone()) {
            missing_uids.push(uid);
        }
    }
    for uid in extract_oopz_mention_uids(row_content(row)) {
        if cache.person(&uid).is_none() && seen_uids.insert(uid.clone()) {
            missing_uids.push(uid);
        }
    }
    if let Some(ref_msg) = row.get("referenceMessage").filter(|v| v.is_object()) {
        collect_row_uids(ref_msg, cache, seen_uids, missing_uids);
    }
}

fn row_missing_image_key(row: &Value, img_keys: &[String]) -> bool {
    if img_keys.is_empty() {
        return false;
    }
    let atts = row
        .get("attachments")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    img_keys.iter().any(|key| {
        !atts
            .iter()
            .any(|a| str_field(a, "fileKey") == *key && !str_field(a, "url").is_empty())
    })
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
    details: &HashMap<String, Vec<Value>>,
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
            if let Some(fetched) = details.get(&msg_id)
                && !fetched.is_empty()
            {
                let mut atts = obj
                    .get("attachments")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                merge_attachments(&mut atts, fetched);
                obj.insert("attachments".into(), Value::Array(atts));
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

fn normalize_media_kind(s: &str) -> Option<&'static str> {
    match s.to_ascii_uppercase().as_str() {
        "IMAGE" => Some("IMAGE"),
        "VIDEO" => Some("VIDEO"),
        "FILE" => Some("FILE"),
        "AUDIO" => Some("AUDIO"),
        "STICKER" => Some("STICKER"),
        _ => None,
    }
}

struct HydrationPlan<'a> {
    missing_uids: Vec<String>,
    msg_ids: Vec<&'a str>,
    media_reqs: Vec<(&'a str, &'static str)>,
    needs_official_stickers: bool,
}

fn collect_hydration_plan<'a>(
    rows: &'a [Value],
    ref_rows: &[Value],
    cache: &OopzCache,
) -> HydrationPlan<'a> {
    let mut missing_uids = Vec::new();
    let mut seen_uids = HashSet::new();
    let mut msg_ids = Vec::new();
    let mut media_reqs: Vec<(&'a str, &'static str)> = Vec::new();
    let mut seen_media: HashSet<(&'a str, &'static str)> = HashSet::new();
    let mut needs_official_stickers = false;
    for r in ref_rows {
        collect_row_uids(r, cache, &mut seen_uids, &mut missing_uids);
        if !parse_oopz_sticker_markers(row_content(r)).0.is_empty() {
            needs_official_stickers = true;
        }
    }
    for r in rows {
        collect_row_uids(r, cache, &mut seen_uids, &mut missing_uids);
        let content = row_content(r);
        if !parse_oopz_sticker_markers(content).0.is_empty() {
            needs_official_stickers = true;
        }
        let Some(id) = r
            .get("messageId")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        msg_ids.push(id);
        let msg_kind = normalize_media_kind(r.get("type").and_then(Value::as_str).unwrap_or(""));
        let atts = r
            .get("attachments")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        let (img_keys, _) = parse_oopz_image_markers(content);
        if atts.is_empty() {
            if let Some(kind) = msg_kind {
                if seen_media.insert((id, kind)) {
                    media_reqs.push((id, kind));
                }
            } else if (is_oopz_image_message(r) || !img_keys.is_empty())
                && seen_media.insert((id, "IMAGE"))
            {
                media_reqs.push((id, "IMAGE"));
            }
        } else {
            for att in atts {
                if str_field(att, "url").is_empty() {
                    let fallback_img =
                        (is_oopz_image_message(r) || !img_keys.is_empty()).then_some("IMAGE");
                    if let Some(kind) = normalize_media_kind(&att_kind_upper(att))
                        .or(msg_kind)
                        .or(fallback_img)
                        && seen_media.insert((id, kind))
                    {
                        media_reqs.push((id, kind));
                    }
                }
            }
            if row_missing_image_key(r, &img_keys) && seen_media.insert((id, "IMAGE")) {
                media_reqs.push((id, "IMAGE"));
            }
        }
    }
    HydrationPlan {
        missing_uids,
        msg_ids,
        media_reqs,
        needs_official_stickers,
    }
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
    let ref_rows = data
        .get("referenceMessages")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    let plan = collect_hydration_plan(rows, ref_rows, cache);
    if !plan.missing_uids.is_empty() {
        let (p_res, n_res) = tokio::join!(api.person_infos(&plan.missing_uids), async {
            if area_id.is_empty() {
                Ok(Value::Null)
            } else {
                api.user_area_nicknames(area_id, &plan.missing_uids).await
            }
        });
        let persons = build_person_map(p_res.ok());
        let nicks = build_nickname_map(n_res.ok());
        cache_person_map(cache, &persons, &nicks);
    }
    let fetch_stickers = plan.needs_official_stickers && !cache.official_stickers_loaded();
    let (react_res, fetched_media, stickers_res) = tokio::join!(
        api.message_reactions(is_dm, &plan.msg_ids),
        api.message_details(is_dm, &plan.media_reqs),
        async {
            if fetch_stickers {
                api.official_stickers().await.ok()
            } else {
                None
            }
        }
    );
    if let Some(raw_stickers) = stickers_res {
        cache.set_official_stickers(parse_official_stickers(&raw_stickers));
    }
    let reactions = react_res
        .ok()
        .map(|v| build_reaction_map(&v))
        .unwrap_or_default();
    let details = fetched_media
        .ok()
        .map(|v| attach_detail_map(&v))
        .unwrap_or_default();
    let mut refs = HashMap::new();
    for r in ref_rows {
        let id = str_field(r, "messageId");
        if !id.is_empty() {
            refs.insert(id, r.clone());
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
