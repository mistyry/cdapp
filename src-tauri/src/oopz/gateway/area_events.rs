use serde_json::{Map, Value, json};

use super::super::api::find_system_group_id;
use super::super::cache::OopzCache;
use super::protocol::{int_any, str_any, unwrap_nested};
use crate::platform::types::{ChannelKind, GatewayEvent};

fn bool_any(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn id_array(v: &Value, key: &str) -> Vec<i64> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|x| match x {
                    Value::Number(n) => n.as_i64(),
                    Value::String(s) => s.trim().parse().ok(),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn sys_event(area: &str, sys_type: &str, body: &Value) -> Vec<GatewayEvent> {
    vec![GatewayEvent::Event(json!({
        "platform": "oopz",
        "type": "SYS_MSG",
        "target_id": area,
        "content": {
            "type": sys_type,
            "body": body
        }
    }))]
}

fn record_system_group_from_groups(area: &str, groups: &Value, cache: &OopzCache) {
    if let Some(gid) = find_system_group_id(groups) {
        cache.set_system_group(area, &gid);
    }
}

fn channel_kind_of(raw_type: &str) -> ChannelKind {
    match raw_type.trim().to_ascii_uppercase().as_str() {
        "TEXT" => ChannelKind::Text,
        "VOICE" => ChannelKind::Voice,
        "ARTICLE" => ChannelKind::Article,
        _ => ChannelKind::Unknown,
    }
}

fn passthrough_with_area(data: &Value, area: &str) -> Value {
    let mut map = data.as_object().cloned().unwrap_or_else(Map::new);
    map.insert("area".into(), Value::String(area.to_owned()));
    Value::Object(map)
}

fn channel_create_body(data: &Value, area: &str, channel: &str) -> Value {
    json!({
        "area": area,
        "channel": channel,
        "name": str_any(data, &["name"]),
        "type": str_any(data, &["type"]),
        "groupId": str_any(data, &["groupId", "group"]),
        "secret": bool_any(data, "secret"),
        "hasPassword": bool_any(data, "hasPassword"),
        "accessControlEnabled": bool_any(data, "accessControlEnabled"),
        "textControlEnabled": bool_any(data, "textControlEnabled"),
        "voiceControlEnabled": bool_any(data, "voiceControlEnabled"),
        "articleControlEnabled": bool_any(data, "articleControlEnabled"),
        "textRoles": id_array(data, "textRoles"),
        "voiceRoles": id_array(data, "voiceRoles"),
        "articleRoles": id_array(data, "articleRoles"),
        "textGapSecond": int_any(data, &["textGapSecond"]),
        "articleGapSecond": int_any(data, &["articleGapSecond"]),
        "commentGapSecond": int_any(data, &["commentGapSecond"]),
        "voiceQuality": str_any(data, &["voiceQuality"]),
        "voiceDelay": str_any(data, &["voiceDelay"]),
        "maxMember": int_any(data, &["maxMember"]),
        "isTemp": bool_any(data, "isTemp")
    })
}

fn channel_setting_body(data: &Value, area: &str, channel: &str) -> Value {
    json!({
        "area": area,
        "channel": channel,
        "name": str_any(data, &["name"]),
        "type": str_any(data, &["type"]),
        "secret": bool_any(data, "secret"),
        "memberPublic": bool_any(data, "memberPublic"),
        "hasPassword": bool_any(data, "hasPassword"),
        "accessControlEnabled": bool_any(data, "accessControlEnabled"),
        "textControlEnabled": bool_any(data, "textControlEnabled"),
        "voiceControlEnabled": bool_any(data, "voiceControlEnabled"),
        "articleControlEnabled": bool_any(data, "articleControlEnabled"),
        "textRoles": id_array(data, "textRoles"),
        "voiceRoles": id_array(data, "voiceRoles"),
        "articleRoles": id_array(data, "articleRoles"),
        "accessibleRoles": id_array(data, "accessibleRoles"),
        "textGapSecond": int_any(data, &["textGapSecond"]),
        "articleGapSecond": int_any(data, &["articleGapSecond"]),
        "commentGapSecond": int_any(data, &["commentGapSecond"]),
        "voiceQuality": str_any(data, &["voiceQuality"]),
        "voiceDelay": str_any(data, &["voiceDelay"]),
        "maxMember": int_any(data, &["maxMember"])
    })
}

fn handle_group_frame(
    event: i64,
    area: &str,
    data: &Value,
    cache: &OopzCache,
) -> Vec<GatewayEvent> {
    match event {
        59 => sys_event(
            area,
            "oopz_group_create",
            &json!({
                "area": area,
                "groupId": str_any(data, &["groupId", "id"]),
                "name": str_any(data, &["name"]),
                "sort": int_any(data, &["sort"])
            }),
        ),
        60 => sys_event(
            area,
            "oopz_group_change",
            &json!({
                "area": area,
                "groupId": str_any(data, &["groupId", "id"]),
                "name": str_any(data, &["name"])
            }),
        ),
        61 => sys_event(
            area,
            "oopz_group_delete",
            &json!({
                "area": area,
                "groupId": str_any(data, &["groupId", "id"])
            }),
        ),
        62 | 63 => {
            let groups = data
                .get("groups")
                .cloned()
                .unwrap_or_else(|| Value::Array(Vec::new()));
            record_system_group_from_groups(area, &groups, cache);
            let sys_type = if event == 62 {
                "oopz_group_drag"
            } else {
                "oopz_channel_drag"
            };
            sys_event(area, sys_type, &json!({ "area": area, "groups": groups }))
        }
        _ => Vec::new(),
    }
}

pub(super) fn handle_area_frame(event: i64, body: &Value, cache: &OopzCache) -> Vec<GatewayEvent> {
    let data = unwrap_nested(body);
    let area = str_any(&data, &["area", "areaId"]);
    if area.is_empty() {
        return Vec::new();
    }
    match event {
        59..=63 => handle_group_frame(event, &area, &data, cache),
        64 => {
            let channel = str_any(&data, &["channel", "id"]);
            if channel.is_empty() {
                return Vec::new();
            }
            let raw_type = str_any(&data, &["type"]);
            cache.record_channel_meta(&area, &channel, channel_kind_of(&raw_type));
            let payload = channel_create_body(&data, &area, &channel);
            sys_event(&area, "oopz_channel_create", &payload)
        }
        15 => {
            let channel = str_any(&data, &["channel", "id"]);
            if channel.is_empty() {
                return Vec::new();
            }
            cache.remove_channel(&channel);
            sys_event(
                &area,
                "oopz_channel_delete",
                &json!({
                    "area": area,
                    "channel": channel,
                    "isNoPeople": bool_any(&data, "isNoPeople")
                }),
            )
        }
        18 => {
            let channel = str_any(&data, &["channel", "id"]);
            if channel.is_empty() {
                return Vec::new();
            }
            let payload = channel_setting_body(&data, &area, &channel);
            sys_event(&area, "oopz_channel_setting_changed", &payload)
        }
        52 => sys_event(
            &area,
            "oopz_role_changed",
            &passthrough_with_area(&data, &area),
        ),
        53 => sys_event(
            &area,
            "oopz_role_order_changed",
            &passthrough_with_area(&data, &area),
        ),
        14 => sys_event(
            &area,
            "oopz_privilege_changed",
            &passthrough_with_area(&data, &area),
        ),
        _ => Vec::new(),
    }
}
