use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Mutex;

use serde_json::{Value, json};

use super::super::GuildFolderEntry;
use super::parse::str_field;
use crate::commands::{AppState, with_oopz};
use crate::error::{AppError, AppResult};
use crate::oopz::cache::OopzSubscriptionItem;

const MAX_OOPZ_GROUP_NAME_CHARS: usize = 20;

pub(super) fn parse_raw_subscriptions(data: &Value) -> Vec<OopzSubscriptionItem> {
    let Some(items) = data.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let id = str_field(item, "id");
        if id.is_empty() {
            continue;
        }
        let item_type = {
            let raw = str_field(item, "itemType");
            if raw.is_empty() {
                "AREA".to_owned()
            } else {
                raw.to_ascii_uppercase()
            }
        };
        out.push(OopzSubscriptionItem {
            id,
            group_id: str_field(item, "groupID"),
            group_name: str_field(item, "groupName"),
            item_type,
        });
    }
    out
}

pub(super) fn build_change_payload(
    prev: &[OopzSubscriptionItem],
    folders: &[GuildFolderEntry],
) -> (
    Vec<Value>,
    Vec<String>,
    Vec<String>,
    HashMap<String, String>,
) {
    let mut old_groups: BTreeSet<String> = BTreeSet::new();
    let mut group_names: HashMap<String, String> = HashMap::new();
    for item in prev {
        if !item.group_id.is_empty() {
            old_groups.insert(item.group_id.clone());
            if !item.group_name.is_empty() {
                group_names
                    .entry(item.group_id.clone())
                    .or_insert_with(|| item.group_name.clone());
            }
        }
    }

    let mut sub_list = Vec::new();
    let mut submitted_ids = HashSet::new();
    let mut new_groups: BTreeSet<String> = BTreeSet::new();
    for folder in folders {
        let gid = folder.id.trim();
        if !gid.is_empty() && !folder.name.is_empty() {
            group_names
                .entry(gid.to_owned())
                .or_insert_with(|| folder.name.clone());
        }
        for id in &folder.guild_ids {
            if id.is_empty() || !submitted_ids.insert(id.clone()) {
                continue;
            }
            if !gid.is_empty() {
                new_groups.insert(gid.to_owned());
            }
            sub_list.push(json!({
                "id": id,
                "groupID": gid,
                "itemType": "AREA",
            }));
        }
    }

    for item in prev {
        if submitted_ids.contains(&item.id) {
            continue;
        }
        if !item.group_id.is_empty() {
            new_groups.insert(item.group_id.clone());
        }
        sub_list.push(json!({
            "id": item.id,
            "groupID": item.group_id,
            "itemType": item.item_type,
        }));
    }

    let create_group: Vec<String> = new_groups.difference(&old_groups).cloned().collect();
    let delete_group: Vec<String> = old_groups.difference(&new_groups).cloned().collect();
    (sub_list, create_group, delete_group, group_names)
}

pub(super) fn parse_change_response(
    resp: &Value,
    group_names: &HashMap<String, String>,
) -> AppResult<(Vec<OopzSubscriptionItem>, Vec<GuildFolderEntry>)> {
    let Value::Array(rows) = resp else {
        return Err(AppError::Format("域排序响应格式异常".into()));
    };
    let mut subs = Vec::with_capacity(rows.len());
    let mut entries: Vec<GuildFolderEntry> = Vec::new();
    let mut folder_index: HashMap<String, usize> = HashMap::new();
    for row in rows {
        let id = str_field(row, "id");
        if id.is_empty() {
            continue;
        }
        let group_id = str_field(row, "groupID");
        let item_type = {
            let raw = str_field(row, "itemType");
            if raw.is_empty() {
                "AREA".to_owned()
            } else {
                raw.to_ascii_uppercase()
            }
        };
        let group_name = if group_id.is_empty() {
            String::new()
        } else {
            group_names.get(&group_id).cloned().unwrap_or_default()
        };
        subs.push(OopzSubscriptionItem {
            id: id.clone(),
            group_id: group_id.clone(),
            group_name: group_name.clone(),
            item_type: item_type.clone(),
        });
        if item_type.eq_ignore_ascii_case("TALKROOM") {
            continue;
        }
        if group_id.is_empty() {
            entries.push(GuildFolderEntry {
                id: String::new(),
                name: String::new(),
                color: None,
                guild_ids: vec![id],
            });
        } else if let Some(&idx) = folder_index.get(&group_id) {
            entries[idx].guild_ids.push(id);
        } else {
            folder_index.insert(group_id.clone(), entries.len());
            entries.push(GuildFolderEntry {
                id: group_id,
                name: group_name,
                color: None,
                guild_ids: vec![id],
            });
        }
    }
    Ok((subs, entries))
}

pub(super) async fn sort_guilds(
    state: &Mutex<AppState>,
    folders: Vec<GuildFolderEntry>,
) -> AppResult<Vec<GuildFolderEntry>> {
    let (resp, cache, group_names) = with_oopz(state, move |api, cache, _| async move {
        let mut prev = cache.subscriptions();
        if prev.is_empty()
            && let Ok(raw) = api.subscribed_areas().await
        {
            prev = parse_raw_subscriptions(&raw);
            cache.set_subscriptions(prev.clone());
        }
        let (sub_list, create_group, delete_group, group_names) =
            build_change_payload(&prev, &folders);
        let resp = api
            .change_subscribed_areas(&sub_list, &create_group, &delete_group)
            .await?;
        Ok((resp, cache, group_names))
    })
    .await?;

    let (subs, result) = parse_change_response(&resp, &group_names)?;
    if !subs.is_empty() {
        let area_ids: Vec<String> = subs
            .iter()
            .filter(|s| !s.item_type.eq_ignore_ascii_case("TALKROOM"))
            .map(|s| s.id.clone())
            .collect();
        cache.set_subscriptions(subs);
        cache.set_areas(area_ids);
    }
    Ok(result)
}

pub(super) async fn update_guild_folder(
    state: &Mutex<AppState>,
    folder_id: &str,
    name: &str,
    mut folders: Vec<GuildFolderEntry>,
) -> AppResult<Vec<GuildFolderEntry>> {
    let trimmed_id = folder_id.trim();
    if trimmed_id.is_empty() || trimmed_id.starts_with("new-") {
        return Err(AppError::Other("分组尚未同步完成".into()));
    }
    if name.chars().count() > MAX_OOPZ_GROUP_NAME_CHARS {
        return Err(AppError::Other("分组名称最多 20 个字符".into()));
    }
    let gid = trimmed_id.to_owned();
    let new_name = name.to_owned();
    let cache = with_oopz(state, move |api, cache, _| async move {
        api.edit_group_name(&gid, &new_name).await?;
        Ok(cache)
    })
    .await?;
    cache.rename_group(trimmed_id, name);
    for entry in &mut folders {
        if entry.id == trimmed_id {
            name.clone_into(&mut entry.name);
        }
    }
    Ok(folders)
}
