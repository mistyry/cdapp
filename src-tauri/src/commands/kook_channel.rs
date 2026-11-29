use std::sync::Mutex;

use tauri::State;

use super::{AppState, lock, note, token_of, with_api_mutex};
use crate::error::AppResult;
use crate::kook::api::{
    KookChannelCreateReq, KookChannelDetail, KookChannelPerms, KookChannelUpdateReq,
    KookMemberCandidate, KookOverwriteUpdated,
};
use crate::platform::UserOverwrite;

fn resolve_guild_hint(
    state: &Mutex<AppState>,
    channel_id: &str,
    explicit: Option<String>,
) -> Option<String> {
    if let Some(g) = explicit.filter(|s| !s.trim().is_empty()) {
        return Some(g);
    }
    lock(state)
        .ok()
        .and_then(|s| s.gate.guild_of(channel_id).map(str::to_owned))
}

fn upsert_detail(state: &Mutex<AppState>, token: &str, guild_id: &str, detail: &KookChannelDetail) {
    if guild_id.is_empty() {
        return;
    }
    let ch = detail.to_channel();
    let has_role_overwrites = detail.has_overwrites_field;
    let has_user_overwrites = detail.has_user_overwrites_field;
    note(state, token, |g| {
        g.upsert_channel(guild_id, ch, has_role_overwrites, has_user_overwrites);
    });
}

#[tauri::command]
pub async fn kook_channel_create(
    req: KookChannelCreateReq,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<KookChannelDetail> {
    let token = token_of(&state)?;
    let detail =
        with_api_mutex(&state, move |a| async move { a.create_channel(&req).await }).await?;
    upsert_detail(&state, &token, &detail.guild_id, &detail);
    Ok(detail)
}

#[tauri::command]
pub async fn kook_channel_detail(
    channel_id: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<KookChannelDetail> {
    let token = token_of(&state)?;
    let detail = with_api_mutex(&state, move |a| async move {
        a.channel_detail(&channel_id).await
    })
    .await?;
    upsert_detail(&state, &token, &detail.guild_id, &detail);
    Ok(detail)
}

#[tauri::command]
pub async fn kook_channel_update(
    req: KookChannelUpdateReq,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<KookChannelDetail> {
    let token = token_of(&state)?;
    let guild_hint = resolve_guild_hint(&state, &req.channel_id, req.guild_id.clone());
    let detail =
        with_api_mutex(&state, move |a| async move { a.update_channel(&req).await }).await?;
    let gid = if detail.guild_id.is_empty() {
        guild_hint.unwrap_or_default()
    } else {
        detail.guild_id.clone()
    };
    upsert_detail(&state, &token, &gid, &detail);
    Ok(detail)
}

#[tauri::command]
pub async fn kook_channel_sort(
    channel_id: String,
    level: i64,
    parent_id: Option<String>,
    guild_id: Option<String>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<KookChannelDetail> {
    let token = token_of(&state)?;
    let guild_hint = resolve_guild_hint(&state, &channel_id, guild_id);
    let gid_for_api = guild_hint.clone();
    let detail = with_api_mutex(&state, move |a| async move {
        a.sort_channel(
            &channel_id,
            level,
            parent_id.as_deref(),
            gid_for_api.as_deref(),
        )
        .await
    })
    .await?;
    let gid = if detail.guild_id.is_empty() {
        guild_hint.unwrap_or_default()
    } else {
        detail.guild_id.clone()
    };
    upsert_detail(&state, &token, &gid, &detail);
    Ok(detail)
}

#[tauri::command]
pub async fn kook_channel_delete(
    channel_id: String,
    guild_id: Option<String>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let token = token_of(&state)?;
    let guild_hint = resolve_guild_hint(&state, &channel_id, guild_id);
    let cid = channel_id.clone();
    with_api_mutex(&state, move |a| async move {
        a.delete_channel(&cid, guild_hint.as_deref()).await
    })
    .await?;
    note(&state, &token, |g| g.remove_channel(&channel_id));
    Ok(())
}

#[tauri::command]
pub async fn kook_channel_perms_get(
    channel_id: String,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<KookChannelPerms> {
    with_api_mutex(&state, move |a| async move {
        a.channel_roles(&channel_id).await
    })
    .await
}

#[tauri::command]
pub async fn kook_channel_role_create(
    channel_id: String,
    role_id: Option<i64>,
    user_id: Option<String>,
    guild_id: Option<String>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let token = token_of(&state)?;
    let guild_hint = resolve_guild_hint(&state, &channel_id, guild_id);
    let cid = channel_id.clone();
    let uid = user_id.clone();
    with_api_mutex(&state, move |a| async move {
        a.create_channel_role(&cid, role_id, uid.as_deref(), guild_hint.as_deref())
            .await
    })
    .await?;
    note(&state, &token, |g| {
        g.set_channel_permission_sync(&channel_id, false);
    });
    Ok(())
}

#[tauri::command]
pub async fn kook_channel_role_update(
    channel_id: String,
    role_id: Option<i64>,
    user_id: Option<String>,
    allow: u64,
    deny: u64,
    guild_id: Option<String>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<KookOverwriteUpdated> {
    let token = token_of(&state)?;
    let guild_hint = resolve_guild_hint(&state, &channel_id, guild_id);
    let cid = channel_id.clone();
    let uid = user_id.clone();
    let updated = with_api_mutex(&state, move |a| async move {
        a.update_channel_role(
            &cid,
            role_id,
            uid.as_deref(),
            allow,
            deny,
            guild_hint.as_deref(),
        )
        .await
    })
    .await?;
    note(&state, &token, |g| {
        g.patch_channel_overwrite(
            &channel_id,
            updated.role_id,
            updated.user_id.as_deref(),
            updated.allow,
            updated.deny,
        );
    });
    Ok(updated)
}

#[tauri::command]
pub async fn kook_channel_role_delete(
    channel_id: String,
    role_id: Option<i64>,
    user_id: Option<String>,
    guild_id: Option<String>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<()> {
    let token = token_of(&state)?;
    let guild_hint = resolve_guild_hint(&state, &channel_id, guild_id);
    let cid = channel_id.clone();
    let uid = user_id.clone();
    with_api_mutex(&state, move |a| async move {
        a.delete_channel_role(&cid, role_id, uid.as_deref(), guild_hint.as_deref())
            .await
    })
    .await?;
    note(&state, &token, |g| {
        g.remove_channel_overwrite(&channel_id, role_id, user_id.as_deref());
    });
    Ok(())
}

#[tauri::command]
pub async fn kook_channel_role_sync(
    channel_id: String,
    guild_id: Option<String>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<KookChannelPerms> {
    let token = token_of(&state)?;
    let guild_hint = resolve_guild_hint(&state, &channel_id, guild_id);
    let cid = channel_id.clone();
    let perms = with_api_mutex(&state, move |a| async move {
        a.sync_channel_roles(&cid, guild_hint.as_deref()).await
    })
    .await?;
    let overwrites = perms.overwrites.clone();
    let user_overwrites: Vec<UserOverwrite> = perms
        .user_overwrites
        .iter()
        .map(|u| UserOverwrite {
            user_id: u.user_id.clone(),
            allow: u.allow,
            deny: u.deny,
        })
        .collect();
    let sync = perms.permission_sync;
    note(&state, &token, |g| {
        g.set_channel_overwrites(&channel_id, sync, overwrites, user_overwrites);
    });
    Ok(perms)
}

#[tauri::command]
pub async fn kook_member_search(
    guild_id: String,
    search: String,
    page: Option<u32>,
    state: State<'_, Mutex<AppState>>,
) -> AppResult<Vec<KookMemberCandidate>> {
    let p = page.unwrap_or(1);
    with_api_mutex(&state, move |a| async move {
        a.search_guild_members(&guild_id, &search, p).await
    })
    .await
}
