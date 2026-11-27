use std::collections::HashSet;
use std::future::Future;
use std::sync::Arc;
use std::time::Instant;

use super::catalog::{KookGameCatalog, KookGameEntry};
use super::custom::{
    CustomActivityItem, merge_custom_items, normalize_display_name, normalize_process_name, now_sec,
};
use super::store::{ActivityStoreData, CustomActivityRule};
use super::sync::{ActivityRuntime, KookClient};
use crate::error::{AppError, AppResult};

pub(super) trait ActivityHost: Send + Sync {
    fn runtime(&self) -> &ActivityRuntime;
    fn kook_token(&self) -> Option<String>;
    fn make_kook_client(&self, token: &str) -> AppResult<Arc<dyn KookClient>>;
    fn expire_kook(&self, token: &str, msg: &str, emit_event: bool);
    fn mutate_store<F>(&self, f: F) -> impl Future<Output = AppResult<()>> + Send
    where
        F: FnOnce(&mut ActivityStoreData) -> bool + Send + 'static;
    fn collect_visible_stems(&self) -> impl Future<Output = AppResult<HashSet<String>>> + Send;
    fn now_instant(&self) -> Instant {
        Instant::now()
    }
    fn now_epoch(&self) -> i64 {
        now_sec()
    }
}

pub(super) async fn handle_kook_unauthorized<H: ActivityHost>(
    host: &H,
    token: &str,
    msg: &str,
    emit_event: bool,
) {
    let rt = host.runtime();
    {
        let mut sink = rt.kook.lock().await;
        if host.kook_token().as_deref() == Some(token) {
            sink.trip_unauthorized(token, msg);
        }
    }
    host.expire_kook(token, msg, emit_event);
}

async fn active_kook_token<H: ActivityHost>(host: &H) -> Option<String> {
    let token = host.kook_token()?;
    let blocked = {
        let sink = host.runtime().kook.lock().await;
        sink.is_token_blocked(&token)
    };
    if blocked {
        handle_kook_unauthorized(host, &token, "登录已失效", true).await;
        return None;
    }
    Some(token)
}

async fn ensure_kook_catalog_read<H: ActivityHost>(host: &H, token: &str) -> AppResult<()> {
    let rt = host.runtime();
    let now = host.now_instant();
    let start_seq = {
        let sink = rt.kook.lock().await;
        if !sink.should_load_catalog_for(token, now, true) {
            return Ok(());
        }
        sink.catalog_mutation_seq()
    };
    let api = match host.make_kook_client(token) {
        Ok(api) => api,
        Err(e) => {
            log::warn!("创建 KOOK 客户端失败：{e}");
            return Ok(());
        }
    };
    match api.games().await {
        Ok(raw) => {
            let catalog = KookGameCatalog::from_raw(&raw);
            let has_custom = !catalog.custom_entries().is_empty();
            let installed = {
                let mut sink = rt.kook.lock().await;
                if host.kook_token().as_deref() == Some(token)
                    && !sink.is_token_blocked(token)
                    && sink.catalog_mutation_seq() == start_seq
                {
                    sink.install_catalog(token, catalog);
                    log::info!("已加载 KOOK 游戏目录");
                    true
                } else {
                    false
                }
            };
            if installed && has_custom {
                rt.wake.notify_one();
            }
            Ok(())
        }
        Err(AppError::Unauthorized(msg)) => {
            handle_kook_unauthorized(host, token, &msg, true).await;
            Ok(())
        }
        Err(e) => {
            {
                let mut sink = rt.kook.lock().await;
                if host.kook_token().as_deref() == Some(token)
                    && !sink.has_loaded_catalog_for(token)
                {
                    sink.mark_catalog_try(token, now);
                }
            }
            log::warn!("获取 KOOK 游戏目录失败：{e}");
            Ok(())
        }
    }
}

async fn ensure_kook_catalog_write<H: ActivityHost>(host: &H, token: &str) -> AppResult<()> {
    enum PostInstall {
        Installed,
        AlreadyLoaded,
        Blocked,
        ChangedToken,
        Race,
    }

    let rt = host.runtime();
    let now = host.now_instant();
    let mut api: Option<Arc<dyn KookClient>> = None;
    for attempt in 0..2 {
        let (blocked, start_seq) = {
            let sink = rt.kook.lock().await;
            if host.kook_token().as_deref() != Some(token) {
                return Err(AppError::Other("登录状态已变更".into()));
            }
            if sink.has_loaded_catalog_for(token) {
                return Ok(());
            }
            if sink.is_token_blocked(token) {
                (true, 0)
            } else {
                (false, sink.catalog_mutation_seq())
            }
        };
        if blocked {
            handle_kook_unauthorized(host, token, "登录已失效", false).await;
            return Err(AppError::Unauthorized("登录已失效".into()));
        }
        let client = if let Some(c) = &api {
            Arc::clone(c)
        } else {
            let c = host.make_kook_client(token)?;
            api = Some(Arc::clone(&c));
            c
        };
        match client.games().await {
            Ok(raw) => {
                let catalog = KookGameCatalog::from_raw(&raw);
                let has_custom = !catalog.custom_entries().is_empty();
                let outcome = {
                    let mut sink = rt.kook.lock().await;
                    if host.kook_token().as_deref() != Some(token) {
                        PostInstall::ChangedToken
                    } else if sink.is_token_blocked(token) {
                        PostInstall::Blocked
                    } else if sink.catalog_mutation_seq() == start_seq {
                        sink.install_catalog(token, catalog);
                        log::info!("已加载 KOOK 游戏目录");
                        PostInstall::Installed
                    } else if sink.has_loaded_catalog_for(token) {
                        PostInstall::AlreadyLoaded
                    } else {
                        PostInstall::Race
                    }
                };
                match outcome {
                    PostInstall::Installed => {
                        if has_custom {
                            rt.wake.notify_one();
                        }
                        return Ok(());
                    }
                    PostInstall::AlreadyLoaded => return Ok(()),
                    PostInstall::Blocked => {
                        handle_kook_unauthorized(host, token, "登录已失效", false).await;
                        return Err(AppError::Unauthorized("登录已失效".into()));
                    }
                    PostInstall::ChangedToken => {
                        return Err(AppError::Other("登录状态已变更".into()));
                    }
                    PostInstall::Race => {
                        if attempt == 0 {
                            continue;
                        }
                        return Err(AppError::Other("游戏目录正在更新".into()));
                    }
                }
            }
            Err(AppError::Unauthorized(msg)) => {
                handle_kook_unauthorized(host, token, &msg, false).await;
                return Err(AppError::Unauthorized(msg));
            }
            Err(e) => {
                {
                    let mut sink = rt.kook.lock().await;
                    if host.kook_token().as_deref() == Some(token)
                        && !sink.has_loaded_catalog_for(token)
                    {
                        sink.mark_catalog_try(token, now);
                    }
                }
                log::warn!("获取 KOOK 游戏目录失败：{e}");
                return Err(e);
            }
        }
    }
    Err(AppError::Other("游戏目录正在更新".into()))
}

pub(super) async fn ensure_kook_catalog_if_needed<H: ActivityHost>(
    host: &H,
    token: &str,
    respect_cooldown: bool,
) -> AppResult<()> {
    if respect_cooldown {
        ensure_kook_catalog_read(host, token).await
    } else {
        ensure_kook_catalog_write(host, token).await
    }
}

pub(super) async fn build_custom_list<H: ActivityHost>(
    host: &H,
) -> AppResult<Vec<CustomActivityItem>> {
    let running_stems = host.collect_visible_stems().await?;
    let rt = host.runtime();
    let local_rules = rt
        .store
        .lock()
        .map(|d| d.custom_games.clone())
        .map_err(|_| AppError::Other("动态状态设置不可用".into()))?;
    let active_processes = rt
        .active_game_processes
        .lock()
        .map(|p| p.to_set())
        .unwrap_or_default();
    let token = host.kook_token();
    let kook_catalog = {
        let sink = rt.kook.lock().await;
        sink.catalog_for_token(token.as_deref())
    };
    let kook_custom = kook_catalog
        .as_ref()
        .map_or_else(Vec::new, KookGameCatalog::custom_entries);
    Ok(merge_custom_items(
        &local_rules,
        &kook_custom,
        &running_stems,
        &active_processes,
    ))
}

pub(super) async fn custom_games<H: ActivityHost>(host: &H) -> AppResult<Vec<CustomActivityItem>> {
    if let Some(token) = active_kook_token(host).await {
        let _ = ensure_kook_catalog_if_needed(host, &token, true).await;
    }
    build_custom_list(host).await
}

pub(super) async fn save_custom_game<H: ActivityHost>(
    host: &H,
    process_name: String,
    display_name: String,
    preserve_hidden: bool,
) -> AppResult<Vec<CustomActivityItem>> {
    let proc_stem = normalize_process_name(&process_name)?;
    let name = normalize_display_name(&display_name)?;
    let now = host.now_epoch();
    let kook_token = active_kook_token(host).await;

    let target_hidden = if preserve_hidden {
        let local_hidden = host
            .runtime()
            .store
            .lock()
            .map_err(|_| AppError::Other("动态状态设置不可用".into()))?
            .custom_games
            .iter()
            .find(|r| r.process_name == proc_stem)
            .map(|r| r.hidden);
        if let Some(h) = local_hidden {
            h
        } else if let Some(ref token) = kook_token {
            ensure_kook_catalog_if_needed(host, token, false).await?;
            let sink = host.runtime().kook.lock().await;
            sink.find_custom_hidden_for_token(token, &proc_stem)
                .unwrap_or(false)
        } else {
            false
        }
    } else {
        false
    };

    if let Some(token) = kook_token {
        let api = host.make_kook_client(&token)?;
        let raw = match api.upsert_custom_game(&name, &proc_stem, now).await {
            Ok(raw) => raw,
            Err(AppError::Unauthorized(msg)) => {
                handle_kook_unauthorized(host, &token, &msg, false).await;
                return Err(AppError::Unauthorized(msg));
            }
            Err(e) => return Err(e),
        };
        let mut entry = KookGameEntry::from_value(&raw)
            .ok_or_else(|| AppError::Format("自定义动态响应格式无效".into()))?;
        if entry.hidden != target_hidden {
            match api.set_custom_game_hidden(entry.id, target_hidden).await {
                Ok(()) => entry.hidden = target_hidden,
                Err(e) => {
                    {
                        let mut sink = host.runtime().kook.lock().await;
                        if host.kook_token().as_deref() == Some(token.as_str()) {
                            sink.upsert_catalog_entry(&token, &proc_stem, entry);
                        }
                    }
                    if let AppError::Unauthorized(ref msg) = e {
                        handle_kook_unauthorized(host, &token, msg, false).await;
                    }
                    return Err(e);
                }
            }
        }
        let mut sink = host.runtime().kook.lock().await;
        if host.kook_token().as_deref() == Some(token.as_str()) {
            sink.upsert_catalog_entry(&token, &proc_stem, entry);
        }
    }

    let stem_for_store = proc_stem.clone();
    let name_for_store = name.clone();
    host.mutate_store(move |candidate| {
        if let Some(existing) = candidate
            .custom_games
            .iter_mut()
            .find(|r| r.process_name == stem_for_store)
        {
            existing.display_name = name_for_store;
            existing.hidden = target_hidden;
            existing.updated_at = now;
        } else {
            candidate.custom_games.push(CustomActivityRule {
                process_name: stem_for_store,
                display_name: name_for_store,
                hidden: target_hidden,
                updated_at: now,
            });
        }
        true
    })
    .await?;

    host.runtime().wake.notify_one();
    build_custom_list(host).await
}

pub(super) async fn set_custom_game_hidden<H: ActivityHost>(
    host: &H,
    process_name: String,
    hidden: bool,
) -> AppResult<Vec<CustomActivityItem>> {
    let proc_stem = normalize_process_name(&process_name)?;
    if let Some(token) = active_kook_token(host).await {
        ensure_kook_catalog_if_needed(host, &token, false).await?;
        let game_ids = {
            let sink = host.runtime().kook.lock().await;
            sink.find_custom_ids_for_token(&token, &proc_stem)
        };
        if !game_ids.is_empty() {
            let api = host.make_kook_client(&token)?;
            let mut applied = Vec::new();
            let mut loop_err: Option<AppError> = None;
            for &id in &game_ids {
                match api.set_custom_game_hidden(id, hidden).await {
                    Ok(()) => applied.push(id),
                    Err(e) => {
                        loop_err = Some(e);
                        break;
                    }
                }
            }
            if !applied.is_empty() {
                let mut sink = host.runtime().kook.lock().await;
                if host.kook_token().as_deref() == Some(token.as_str()) {
                    sink.set_catalog_hidden(&token, &proc_stem, &applied, hidden);
                }
            }
            if let Some(e) = loop_err {
                if let AppError::Unauthorized(ref msg) = e {
                    handle_kook_unauthorized(host, &token, msg, false).await;
                }
                return Err(e);
            }
        }
    }

    let stem_for_store = proc_stem.clone();
    host.mutate_store(move |candidate| {
        if let Some(rule) = candidate
            .custom_games
            .iter_mut()
            .find(|r| r.process_name == stem_for_store)
        {
            rule.hidden = hidden;
            return true;
        }
        false
    })
    .await?;

    host.runtime().wake.notify_one();
    build_custom_list(host).await
}

pub(super) async fn delete_custom_game<H: ActivityHost>(
    host: &H,
    process_name: String,
) -> AppResult<Vec<CustomActivityItem>> {
    let proc_stem = normalize_process_name(&process_name)?;
    if let Some(token) = active_kook_token(host).await {
        ensure_kook_catalog_if_needed(host, &token, false).await?;
        let game_ids = {
            let sink = host.runtime().kook.lock().await;
            sink.find_custom_ids_for_token(&token, &proc_stem)
        };
        if !game_ids.is_empty() {
            let api = host.make_kook_client(&token)?;
            let mut applied = Vec::new();
            let mut loop_err: Option<AppError> = None;
            for &id in &game_ids {
                match api.delete_custom_game(id).await {
                    Ok(()) => applied.push(id),
                    Err(e) => {
                        loop_err = Some(e);
                        break;
                    }
                }
            }
            if !applied.is_empty() {
                let mut sink = host.runtime().kook.lock().await;
                if host.kook_token().as_deref() == Some(token.as_str()) {
                    sink.remove_catalog_entries(&token, &proc_stem, &applied);
                }
            }
            if let Some(e) = loop_err {
                if let AppError::Unauthorized(ref msg) = e {
                    handle_kook_unauthorized(host, &token, msg, false).await;
                }
                return Err(e);
            }
        }
    }

    let stem_for_store = proc_stem.clone();
    host.mutate_store(move |candidate| {
        let before = candidate.custom_games.len();
        candidate
            .custom_games
            .retain(|r| r.process_name != stem_for_store);
        candidate.custom_games.len() != before
    })
    .await?;

    host.runtime().wake.notify_one();
    build_custom_list(host).await
}
