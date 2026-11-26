use std::collections::HashSet;

use serde_json::Value;

use super::protocol::str_any;

pub(super) fn valid_marker_id(s: &str) -> bool {
    (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn is_image_marker_dims(dims: &str) -> bool {
    if dims.is_empty() {
        return true;
    }
    dims.strip_prefix('w')
        .and_then(|s| s.split_once('h'))
        .is_some_and(|(w, h)| {
            !w.is_empty()
                && !h.is_empty()
                && w.bytes().all(|b| b.is_ascii_digit())
                && h.bytes().all(|b| b.is_ascii_digit())
        })
}

pub(crate) fn parse_oopz_image_markers(content: &str) -> (Vec<String>, bool) {
    let mut keys = Vec::new();
    let mut has_other = false;
    let mut rest = content;
    while !rest.is_empty() {
        if let Some(after_prefix) = rest.strip_prefix("![IMAGE")
            && let Some((dims, after_open)) = after_prefix.split_once("](")
            && is_image_marker_dims(dims)
            && let Some((key, tail)) = after_open.split_once(')')
            && !key.is_empty()
            && !key.chars().any(char::is_whitespace)
        {
            keys.push(key.to_owned());
            rest = tail;
            continue;
        }
        let mut chars = rest.chars();
        if let Some(ch) = chars.next() {
            if !ch.is_whitespace() {
                has_other = true;
            }
            rest = chars.as_str();
        } else {
            break;
        }
    }
    let only_images = !keys.is_empty() && !has_other;
    (keys, only_images)
}

pub(crate) fn parse_oopz_sticker_markers(content: &str) -> (Vec<String>, bool) {
    let mut ids = Vec::new();
    let mut has_other = false;
    let mut rest = content;
    while !rest.is_empty() {
        if let Some(after_prefix) = rest.strip_prefix("![STICKER](")
            && let Some((raw_id, tail)) = after_prefix.split_once(')')
        {
            let id = raw_id
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
                .or_else(|| raw_id.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
                .unwrap_or(raw_id);
            if valid_marker_id(id) {
                ids.push(id.to_owned());
                rest = tail;
                continue;
            }
        }
        let mut chars = rest.chars();
        if let Some(ch) = chars.next() {
            if !ch.is_whitespace() {
                has_other = true;
            }
            rest = chars.as_str();
        } else {
            break;
        }
    }
    let only_stickers = !ids.is_empty() && !has_other;
    (ids, only_stickers)
}

pub(crate) fn extract_oopz_mention_uids(content: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut rest = content;
    while let Some(pos) = rest.find("(met)") {
        let after = &rest[pos + 5..];
        let Some(end) = after.find("(met)") else {
            break;
        };
        let id = &after[..end];
        if id != "all" && id != "here" && valid_marker_id(id) && seen.insert(id.to_owned()) {
            out.push(id.to_owned());
        }
        rest = &after[end + 5..];
    }
    out
}

pub(crate) fn render_oopz_preview_text<F>(content: &str, mut lookup_name: F) -> String
where
    F: FnMut(&str) -> Option<String>,
{
    let mut out = String::with_capacity(content.len());
    let mut rest = content;
    while !rest.is_empty() {
        if let Some(after_prefix) = rest.strip_prefix("![IMAGE")
            && let Some((dims, after_open)) = after_prefix.split_once("](")
            && is_image_marker_dims(dims)
            && let Some((key, tail)) = after_open.split_once(')')
            && !key.is_empty()
            && !key.chars().any(char::is_whitespace)
        {
            out.push_str(" [图片] ");
            rest = tail;
            continue;
        }
        if let Some(after_prefix) = rest.strip_prefix("![STICKER](")
            && let Some((raw_id, tail)) = after_prefix.split_once(')')
        {
            let id = raw_id
                .strip_prefix('\'')
                .and_then(|s| s.strip_suffix('\''))
                .or_else(|| raw_id.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
                .unwrap_or(raw_id);
            if valid_marker_id(id) {
                out.push_str(" [贴纸] ");
                rest = tail;
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix("(met)")
            && let Some(end) = after.find("(met)")
        {
            let id = &after[..end];
            if id == "all" {
                out.push_str("@全体成员");
                rest = &after[end + 5..];
                continue;
            }
            if id == "here" {
                out.push_str("@在线成员");
                rest = &after[end + 5..];
                continue;
            }
            if valid_marker_id(id) {
                if let Some(name) = lookup_name(id).filter(|s| !s.is_empty()) {
                    out.push('@');
                    out.push_str(&name);
                } else {
                    out.push_str("@未知用户");
                }
                rest = &after[end + 5..];
                continue;
            }
        }
        let mut chars = rest.chars();
        if let Some(ch) = chars.next() {
            let cp = u32::from(ch);
            if let Some(name) = crate::oopz::emoji_font::oopz_pua_name(cp) {
                out.push('[');
                out.push_str(name);
                out.push(']');
            } else if crate::oopz::emoji_font::is_private_use_cp(cp) {
                out.push_str("[表情]");
            } else {
                out.push(ch);
            }
            rest = chars.as_str();
        } else {
            break;
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(crate) fn is_oopz_image_message(raw: &Value) -> bool {
    let raw_type = str_any(raw, &["type"]);
    if raw_type.eq_ignore_ascii_case("IMAGE") {
        return true;
    }
    if !raw_type.is_empty() && !raw_type.eq_ignore_ascii_case("TEXT") {
        return false;
    }
    if raw.get("rawImage").is_some_and(Value::is_object) {
        return true;
    }
    if raw
        .get("attachments")
        .and_then(Value::as_array)
        .is_some_and(|atts| {
            atts.iter()
                .any(|a| str_any(a, &["attachmentType", "type"]).eq_ignore_ascii_case("IMAGE"))
        })
    {
        return true;
    }
    let content = raw
        .get("content")
        .and_then(Value::as_str)
        .or_else(|| raw.get("text").and_then(Value::as_str))
        .unwrap_or_default();
    parse_oopz_image_markers(content).1
}
