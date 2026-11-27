use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::super::CATALOG_RETRY_COOLDOWN;
use super::{KookClient, KookSink};
use crate::activity::catalog::{KookGameCatalog, KookGameEntry};
use crate::activity::collector::{SystemSnapshot, is_ignored_stem};
use crate::activity::custom::{normalize_process_name, now_sec};
use crate::activity::music::MusicPlayer;
use crate::activity::store::CustomActivityRule;
use crate::error::AppError;

const CUSTOM_SYNC_BACKOFF: Duration = Duration::from_secs(60);

impl KookSink {
    pub(crate) fn is_token_blocked(&self, token: &str) -> bool {
        self.blocked_token.as_deref() == Some(token)
    }

    pub(crate) fn has_loaded_catalog_for(&self, token: &str) -> bool {
        self.blocked_token.as_deref() != Some(token)
            && self.token.as_deref() == Some(token)
            && self.catalog.is_loaded()
    }

    pub(crate) fn catalog_mutation_seq(&self) -> u64 {
        self.catalog_mutation_seq
    }

    pub(crate) fn should_load_catalog_for(
        &self,
        token: &str,
        now: Instant,
        respect_cooldown: bool,
    ) -> bool {
        if self.blocked_token.as_deref() == Some(token) {
            return false;
        }
        if self.token.as_deref() != Some(token) {
            return true;
        }
        if self.catalog.is_loaded() {
            return false;
        }
        if respect_cooldown
            && self
                .last_catalog_try
                .is_some_and(|t| now.saturating_duration_since(t) < CATALOG_RETRY_COOLDOWN)
        {
            return false;
        }
        true
    }

    #[cfg(test)]
    pub(crate) fn needs_catalog_for(&self, token: &str) -> bool {
        self.should_load_catalog_for(token, Instant::now(), false)
    }

    pub(crate) fn mark_catalog_try(&mut self, token: &str, now: Instant) {
        if self.token.as_deref() != Some(token) {
            self.reset_all();
            self.token = Some(token.to_owned());
        }
        self.last_catalog_try = Some(now);
    }

    pub(crate) fn install_catalog(&mut self, token: &str, catalog: KookGameCatalog) {
        if self.token.as_deref() != Some(token) {
            self.reset_all();
            self.token = Some(token.to_owned());
        }
        self.catalog = catalog;
        self.last_catalog_try = Some(Instant::now());
        self.catalog_mutation_seq = self.catalog_mutation_seq.wrapping_add(1);
    }

    pub(crate) fn upsert_catalog_entry(
        &mut self,
        token: &str,
        proc_stem: &str,
        entry: KookGameEntry,
    ) {
        if self.token.as_deref() != Some(token) {
            self.reset_all();
            self.token = Some(token.to_owned());
        }
        self.catalog.upsert_entry(entry);
        self.custom_sync_backoff.remove(proc_stem);
        self.catalog_mutation_seq = self.catalog_mutation_seq.wrapping_add(1);
    }

    pub(crate) fn set_catalog_hidden(
        &mut self,
        token: &str,
        proc_stem: &str,
        game_ids: &[i64],
        hidden: bool,
    ) {
        if self.token.as_deref() == Some(token) {
            for &id in game_ids {
                let _ = self.catalog.set_custom_hidden(id, hidden);
            }
            self.custom_sync_backoff.remove(proc_stem);
            self.catalog_mutation_seq = self.catalog_mutation_seq.wrapping_add(1);
        }
    }

    pub(crate) fn remove_catalog_entries(
        &mut self,
        token: &str,
        proc_stem: &str,
        game_ids: &[i64],
    ) {
        if self.token.as_deref() == Some(token) {
            for &id in game_ids {
                let _ = self.catalog.remove_by_id(id);
            }
            self.custom_sync_backoff.remove(proc_stem);
            self.catalog_mutation_seq = self.catalog_mutation_seq.wrapping_add(1);
        }
    }

    pub(crate) fn catalog_for_token(&self, token: Option<&str>) -> Option<KookGameCatalog> {
        let tok = token?;
        (self.blocked_token.as_deref() != Some(tok) && self.token.as_deref() == Some(tok))
            .then(|| self.catalog.clone())
    }

    pub(crate) fn find_custom_ids_for_token(&self, token: &str, proc_stem: &str) -> Vec<i64> {
        if self.blocked_token.as_deref() == Some(token) || self.token.as_deref() != Some(token) {
            return Vec::new();
        }
        self.catalog
            .find_custom_by_process(proc_stem)
            .into_iter()
            .map(|e| e.id)
            .collect()
    }

    pub(crate) fn find_custom_hidden_for_token(
        &self,
        token: &str,
        proc_stem: &str,
    ) -> Option<bool> {
        if self.blocked_token.as_deref() == Some(token) || self.token.as_deref() != Some(token) {
            return None;
        }
        self.catalog
            .find_custom_by_process(proc_stem)
            .into_iter()
            .next()
            .map(|e| e.hidden)
    }

    #[must_use]
    pub(crate) fn oopz_cloud_custom_rules(
        &self,
        local_rules: &[CustomActivityRule],
    ) -> Vec<CustomActivityRule> {
        let Some(tok) = self.token.as_deref() else {
            return Vec::new();
        };
        if self.blocked_token.as_deref() == Some(tok) || !self.catalog.is_loaded() {
            return Vec::new();
        }
        let local_procs: HashSet<&str> = local_rules
            .iter()
            .map(|r| r.process_name.as_str())
            .collect();
        let mut best_by_proc: HashMap<String, &KookGameEntry> = HashMap::new();
        for entry in self.catalog.custom_entries() {
            if !entry.is_custom || !entry.activity_shown || entry.hidden {
                continue;
            }
            for raw_proc in &entry.process_names {
                let Ok(stem) = normalize_process_name(raw_proc) else {
                    continue;
                };
                if local_procs.contains(stem.as_str()) {
                    continue;
                }
                let replace = best_by_proc
                    .get(&stem)
                    .is_none_or(|prev| (entry.created_at, entry.id) > (prev.created_at, prev.id));
                if replace {
                    best_by_proc.insert(stem, entry);
                }
            }
        }
        let mut out: Vec<CustomActivityRule> = best_by_proc
            .into_iter()
            .map(|(process_name, entry)| CustomActivityRule {
                process_name,
                display_name: entry.name.clone(),
                hidden: false,
                updated_at: entry.created_at,
            })
            .collect();
        out.sort_by(|a, b| {
            (Reverse(a.updated_at), a.process_name.as_str())
                .cmp(&(Reverse(b.updated_at), b.process_name.as_str()))
        });
        out
    }

    async fn ensure_local_rule_synced(
        &mut self,
        client: &Arc<dyn KookClient>,
        token: &str,
        rule: &CustomActivityRule,
        now: Instant,
    ) -> Option<Option<(i64, String, bool, String)>> {
        if let Some(entry) = self
            .catalog
            .find_custom_by_process(&rule.process_name)
            .into_iter()
            .next()
            && entry.name == rule.display_name
            && !entry.hidden
            && entry.activity_shown
        {
            return Some(Some((
                entry.id,
                entry.name.clone(),
                entry.is_application,
                rule.process_name.clone(),
            )));
        }
        if self
            .custom_sync_backoff
            .get(&rule.process_name)
            .is_some_and(|t| now.saturating_duration_since(*t) < CUSTOM_SYNC_BACKOFF)
        {
            return Some(None);
        }
        match client
            .upsert_custom_game(&rule.display_name, &rule.process_name, now_sec())
            .await
        {
            Ok(raw) => {
                let Some(mut entry) = KookGameEntry::from_value(&raw) else {
                    log::warn!("解析 KOOK 自定义动态响应失败");
                    self.custom_sync_backoff
                        .insert(rule.process_name.clone(), now);
                    return Some(None);
                };
                if entry.hidden {
                    match client.set_custom_game_hidden(entry.id, false).await {
                        Ok(()) => entry.hidden = false,
                        Err(AppError::Unauthorized(m)) => {
                            self.trip_unauthorized(token, &m);
                            return None;
                        }
                        Err(e) => {
                            log::warn!("取消 KOOK 自定义动态隐藏失败：{e}");
                            self.custom_sync_backoff
                                .insert(rule.process_name.clone(), now);
                            return Some(None);
                        }
                    }
                }
                let resolved = (
                    entry.id,
                    entry.name.clone(),
                    entry.is_application,
                    rule.process_name.clone(),
                );
                self.catalog.upsert_entry(entry);
                self.catalog_mutation_seq = self.catalog_mutation_seq.wrapping_add(1);
                self.custom_sync_backoff.remove(&rule.process_name);
                Some(Some(resolved))
            }
            Err(AppError::Unauthorized(m)) => {
                self.trip_unauthorized(token, &m);
                None
            }
            Err(e) => {
                log::warn!("同步 KOOK 自定义动态失败：{e}");
                self.custom_sync_backoff
                    .insert(rule.process_name.clone(), now);
                Some(None)
            }
        }
    }

    pub(super) async fn resolve_game(
        &mut self,
        client: &Arc<dyn KookClient>,
        token: &str,
        snapshot: &SystemSnapshot,
        custom_games: &[CustomActivityRule],
        now: Instant,
    ) -> Option<Option<(i64, String, bool, String)>> {
        let mut local_hits: Vec<&CustomActivityRule> = custom_games
            .iter()
            .filter(|rule| {
                !rule.hidden
                    && snapshot
                        .processes
                        .iter()
                        .any(|p| p.has_visible_window && p.stem_lower == rule.process_name)
            })
            .collect();
        local_hits.sort_by_key(|r| (Reverse(r.updated_at), r.process_name.as_str()));

        for rule in local_hits {
            if let Some(hit) = self
                .ensure_local_rule_synced(client, token, rule, now)
                .await?
            {
                return Some(Some(hit));
            }
        }

        if let Some((entry, proc_info)) =
            self.catalog
                .match_cloud_custom(&snapshot.processes, |_, p| {
                    is_ignored_stem(&p.stem_lower)
                        || MusicPlayer::from_process_stem(&p.stem_lower).is_some()
                        || custom_games
                            .iter()
                            .any(|r| r.hidden && r.process_name == p.stem_lower)
                })
        {
            return Some(Some((
                entry.id,
                entry.name.clone(),
                entry.is_application,
                proc_info.stem_lower.clone(),
            )));
        }

        if let Some((entry, proc_info)) = self.catalog.match_official(&snapshot.processes) {
            return Some(Some((
                entry.id,
                entry.name.clone(),
                entry.is_application,
                proc_info.stem_lower.clone(),
            )));
        }
        Some(None)
    }
}
