use std::collections::HashSet;
use std::sync::Mutex;

use serde_json::{Value, json};

use super::super::GuildFolderEntry;
use crate::commands::{AppState, api_from, with_api_mutex};
use crate::error::{AppError, AppResult};

const MAX_KOOK_FOLDER_NAME_CHARS: usize = 32;

pub(super) fn normalize_kook_folders(folders: Vec<GuildFolderEntry>) -> Vec<GuildFolderEntry> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(folders.len());
    for entry in folders {
        let guild_ids: Vec<String> = entry
            .guild_ids
            .into_iter()
            .filter(|id| !id.is_empty() && seen.insert(id.clone()))
            .collect();
        if guild_ids.is_empty() {
            continue;
        }
        let id = entry.id.trim().to_owned();
        if id.is_empty() {
            for gid in guild_ids {
                out.push(GuildFolderEntry {
                    id: String::new(),
                    name: String::new(),
                    color: None,
                    guild_ids: vec![gid],
                });
            }
        } else {
            out.push(GuildFolderEntry {
                id,
                name: entry.name,
                color: entry.color.filter(|&c| c <= 0x00ff_ffff),
                guild_ids,
            });
        }
    }
    out
}

pub(super) fn kook_folder_values(folders: &[GuildFolderEntry]) -> Vec<Value> {
    folders
        .iter()
        .map(|entry| {
            json!({
                "id": entry.id,
                "name": entry.name,
                "color": entry.color,
                "guild_ids": entry.guild_ids,
            })
        })
        .collect()
}

pub(super) async fn sort_guilds(
    state: &Mutex<AppState>,
    folders: Vec<GuildFolderEntry>,
) -> AppResult<Vec<GuildFolderEntry>> {
    let _ = api_from(state)?;
    let clean = normalize_kook_folders(folders);
    if clean.is_empty() {
        return Err(AppError::Other("服务器列表为空".into()));
    }
    let payload = kook_folder_values(&clean);
    with_api_mutex(state, move |a| async move {
        a.sort_guilds(&payload, Some(0)).await
    })
    .await?;
    Ok(clean)
}

pub(super) async fn update_guild_folder(
    state: &Mutex<AppState>,
    folder_id: &str,
    name: &str,
    color: Option<u32>,
    folders: Vec<GuildFolderEntry>,
) -> AppResult<Vec<GuildFolderEntry>> {
    let trimmed_id = folder_id.trim();
    if trimmed_id.is_empty() {
        return Err(AppError::Other("文件夹 ID 无效".into()));
    }
    if name.chars().count() > MAX_KOOK_FOLDER_NAME_CHARS {
        return Err(AppError::Other("文件夹名称最多 32 个字符".into()));
    }
    let mut clean = normalize_kook_folders(folders);
    let Some(target) = clean.iter_mut().find(|entry| entry.id == trimmed_id) else {
        return Err(AppError::Other("未找到目标文件夹".into()));
    };
    name.clone_into(&mut target.name);
    if let Some(c) = color.filter(|&c| c <= 0x00ff_ffff) {
        target.color = Some(c);
    }
    let payload = kook_folder_values(&clean);
    with_api_mutex(state, move |a| async move {
        a.sort_guilds(&payload, None).await
    })
    .await?;
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_dedups_splits_standalone_and_filters_invalid_colors() {
        let out = normalize_kook_folders(vec![
            GuildFolderEntry {
                id: String::new(),
                name: "ignored".into(),
                color: Some(123),
                guild_ids: vec!["g1".into(), String::new(), "g2".into()],
            },
            GuildFolderEntry {
                id: " f1 ".into(),
                name: "组一".into(),
                color: Some(0x01ff_ffff),
                guild_ids: vec!["g2".into(), "g3".into(), "g3".into()],
            },
            GuildFolderEntry {
                id: "f2".into(),
                name: "空".into(),
                color: Some(0x008f_8fff),
                guild_ids: vec!["g1".into()],
            },
        ]);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].id, "");
        assert_eq!(out[0].guild_ids, vec!["g1"]);
        assert_eq!(out[1].id, "");
        assert_eq!(out[1].guild_ids, vec!["g2"]);
        assert_eq!(out[2].id, "f1");
        assert_eq!(out[2].name, "组一");
        assert_eq!(out[2].color, None);
        assert_eq!(out[2].guild_ids, vec!["g3"]);
    }

    #[tokio::test]
    async fn update_guild_folder_validates_id_and_max_length() {
        let state = Mutex::new(AppState::default());
        let sample = vec![GuildFolderEntry {
            id: "f1".into(),
            name: String::new(),
            color: None,
            guild_ids: vec!["g1".into()],
        }];
        assert_eq!(
            update_guild_folder(&state, "  ", "组", None, sample.clone())
                .await
                .unwrap_err()
                .to_string(),
            "文件夹 ID 无效"
        );
        let too_long = "a".repeat(33);
        assert_eq!(
            update_guild_folder(&state, "f1", &too_long, None, sample)
                .await
                .unwrap_err()
                .to_string(),
            "文件夹名称最多 32 个字符"
        );
    }
}
