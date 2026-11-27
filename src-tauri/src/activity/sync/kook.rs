mod client;
mod custom;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tauri::{AppHandle, Manager};

pub(crate) use self::client::KookClient;
use super::{CATALOG_RETRY_COOLDOWN, SinkSyncResult};
use crate::activity::catalog::KookGameCatalog;
use crate::activity::collector::SystemSnapshot;
use crate::activity::music::DetectedMusic;
use crate::activity::store::{ActivityPrefs, CustomActivityRule};
use crate::commands::AppState;
use crate::error::{AppError, AppResult};
use crate::kook::api::Api as KookApi;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum KookAuthState {
    LoggedOut,
    Disconnected { token: String },
    Ready { token: String, session_id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PublishedKookGame {
    id: i64,
    name: String,
    is_app: bool,
    process_stem: String,
}

#[derive(Default)]
pub(crate) struct KookSink {
    pub(super) token: Option<String>,
    client: Option<Arc<dyn KookClient>>,
    pub(super) catalog: KookGameCatalog,
    pub(super) last_catalog_try: Option<Instant>,
    pub(super) catalog_mutation_seq: u64,
    last_session_id: Option<String>,
    suppressed_session_id: Option<String>,
    pub(super) blocked_token: Option<String>,
    last_game: Option<PublishedKookGame>,
    last_music: Option<(String, String, String)>,
    dirty_game: bool,
    dirty_music: bool,
    pub(super) custom_sync_backoff: HashMap<String, Instant>,
}

impl KookSink {
    pub(super) fn auth_state(app: &AppHandle) -> KookAuthState {
        let state = app.state::<Mutex<AppState>>();
        let Ok(s) = state.lock() else {
            return KookAuthState::LoggedOut;
        };
        match (s.token.clone(), s.session_id.clone()) {
            (Some(token), Some(session_id)) => KookAuthState::Ready { token, session_id },
            (Some(token), None) => KookAuthState::Disconnected { token },
            (None, _) => KookAuthState::LoggedOut,
        }
    }

    pub(super) fn reset_all(&mut self) {
        self.token = None;
        self.client = None;
        self.catalog = KookGameCatalog::default();
        self.last_catalog_try = None;
        self.catalog_mutation_seq = self.catalog_mutation_seq.wrapping_add(1);
        self.last_session_id = None;
        self.suppressed_session_id = None;
        self.blocked_token = None;
        self.last_game = None;
        self.last_music = None;
        self.dirty_game = false;
        self.dirty_music = false;
        self.custom_sync_backoff.clear();
    }

    pub(super) fn on_disconnected(&mut self, token: &str) {
        if self.token.as_deref() != Some(token) {
            self.reset_all();
            self.token = Some(token.to_owned());
            return;
        }
        self.last_session_id = None;
        self.last_game = None;
        self.last_music = None;
        self.dirty_game = false;
        self.dirty_music = false;
    }

    pub(crate) fn trip_unauthorized(&mut self, token: &str, err: &str) {
        log::warn!("KOOK 动态上报凭据失效：{err}");
        self.blocked_token = Some(token.to_owned());
        self.client = None;
        self.last_game = None;
        self.last_music = None;
        self.dirty_game = false;
        self.dirty_music = false;
    }

    fn get_or_build_client<F>(&mut self, token: &str, make_client: F) -> Option<Arc<dyn KookClient>>
    where
        F: FnOnce(&str) -> AppResult<Arc<dyn KookClient>>,
    {
        if let Some(c) = &self.client {
            return Some(Arc::clone(c));
        }
        let built = make_client(token).ok()?;
        self.client = Some(Arc::clone(&built));
        Some(built)
    }

    async fn ensure_catalog(
        &mut self,
        client: &Arc<dyn KookClient>,
        token: &str,
        now: Instant,
    ) -> bool {
        if self.catalog.is_loaded() {
            return true;
        }
        if self
            .last_catalog_try
            .is_some_and(|t| now.saturating_duration_since(t) < CATALOG_RETRY_COOLDOWN)
        {
            return true;
        }
        self.last_catalog_try = Some(now);
        match client.games().await {
            Ok(v) => {
                self.catalog = KookGameCatalog::from_raw(&v);
                self.catalog_mutation_seq = self.catalog_mutation_seq.wrapping_add(1);
                log::info!("已加载 KOOK 游戏目录");
                true
            }
            Err(AppError::Unauthorized(m)) => {
                self.trip_unauthorized(token, &m);
                false
            }
            Err(e) => {
                log::warn!("获取 KOOK 游戏目录失败：{e}");
                true
            }
        }
    }

    fn desired_music(music: Option<&DetectedMusic>) -> Option<(String, String, String)> {
        let m = music?;
        let sw = m.player.kook_software()?;
        let title = m.title.trim();
        if title.is_empty() {
            return None;
        }
        let singer = if m.artist.trim().is_empty() {
            m.player.oopz_music_state()
        } else {
            m.artist.trim()
        };
        Some((sw.to_owned(), singer.to_owned(), title.to_owned()))
    }

    fn summary(&self) -> Option<String> {
        if let Some(game) = &self.last_game {
            let verb = if game.is_app {
                "正在用"
            } else {
                "正在玩"
            };
            return Some(format!("{verb} {}", game.name));
        }
        if let Some((_, _, title)) = &self.last_music {
            return Some(format!("正在听 {title}"));
        }
        None
    }

    pub(super) async fn sync(
        &mut self,
        app: &AppHandle,
        prefs: ActivityPrefs,
        custom_games: &[CustomActivityRule],
        snapshot: &SystemSnapshot,
        now: Instant,
    ) -> SinkSyncResult {
        self.sync_with(
            Self::auth_state(app),
            prefs,
            custom_games,
            snapshot,
            now,
            |tok| Ok(Arc::new(KookApi::new(Some(tok.to_owned()))?)),
        )
        .await
    }

    async fn sync_game(
        &mut self,
        client: &Arc<dyn KookClient>,
        token: &str,
        session_id: &str,
        want_game: Option<PublishedKookGame>,
    ) -> bool {
        if let (Some(prev), Some(next)) = (&self.last_game, &want_game)
            && prev.id == next.id
            && prev.name == next.name
            && prev.is_app == next.is_app
        {
            self.last_game = want_game;
            return true;
        }
        if self.last_game.is_none() && want_game.is_none() {
            return true;
        }
        if let (Some(prev), Some(next)) = (&self.last_game, &want_game)
            && prev.id == next.id
            && prev.name != next.name
        {
            match client.set_game_activity(0, session_id).await {
                Ok(()) => self.last_game = None,
                Err(AppError::Unauthorized(m)) => {
                    self.trip_unauthorized(token, &m);
                    return false;
                }
                Err(e) => {
                    log::warn!("刷新 KOOK 游戏动态前清空失败：{e}");
                    return true;
                }
            }
        }
        match &want_game {
            Some(game) => {
                self.dirty_game = true;
                let res = client.set_game_activity(game.id, session_id).await;
                self.dirty_game = false;
                match res {
                    Ok(()) => self.last_game = want_game,
                    Err(AppError::Unauthorized(m)) => {
                        self.trip_unauthorized(token, &m);
                        return false;
                    }
                    Err(e) => log::warn!("上报 KOOK 游戏动态失败：{e}"),
                }
            }
            None if self.last_game.is_some() => match client.set_game_activity(0, session_id).await
            {
                Ok(()) => self.last_game = None,
                Err(AppError::Unauthorized(m)) => {
                    self.trip_unauthorized(token, &m);
                    return false;
                }
                Err(e) => log::warn!("清空 KOOK 游戏动态失败：{e}"),
            },
            None => {}
        }
        true
    }

    async fn sync_music(
        &mut self,
        client: &Arc<dyn KookClient>,
        token: &str,
        session_id: &str,
        want_music: Option<(String, String, String)>,
    ) -> bool {
        if want_music == self.last_music {
            return true;
        }
        match &want_music {
            Some((sw, singer, name)) => {
                self.dirty_music = true;
                let res = client
                    .set_music_activity(sw, singer, name, session_id)
                    .await;
                self.dirty_music = false;
                match res {
                    Ok(()) => self.last_music = want_music,
                    Err(AppError::Unauthorized(m)) => {
                        self.trip_unauthorized(token, &m);
                        return false;
                    }
                    Err(e) => log::warn!("上报 KOOK 音乐动态失败：{e}"),
                }
            }
            None if self.last_music.is_some() => {
                match client.clear_music_activity(session_id).await {
                    Ok(()) => self.last_music = None,
                    Err(AppError::Unauthorized(m)) => {
                        self.trip_unauthorized(token, &m);
                        return false;
                    }
                    Err(e) => log::warn!("清空 KOOK 音乐动态失败：{e}"),
                }
            }
            None => {}
        }
        true
    }

    pub(super) async fn sync_with<F>(
        &mut self,
        auth: KookAuthState,
        prefs: ActivityPrefs,
        custom_games: &[CustomActivityRule],
        snapshot: &SystemSnapshot,
        now: Instant,
        make_client: F,
    ) -> SinkSyncResult
    where
        F: FnOnce(&str) -> AppResult<Arc<dyn KookClient>>,
    {
        let (token, session_id) = match auth {
            KookAuthState::LoggedOut => {
                self.reset_all();
                return SinkSyncResult::default();
            }
            KookAuthState::Disconnected { token } => {
                self.on_disconnected(&token);
                return SinkSyncResult::default();
            }
            KookAuthState::Ready { token, session_id } => (token, session_id),
        };
        if self.token.as_deref() != Some(token.as_str()) {
            self.reset_all();
            self.token = Some(token.clone());
        }
        if self.blocked_token.as_deref() == Some(token.as_str())
            || self.suppressed_session_id.as_deref() == Some(session_id.as_str())
        {
            return SinkSyncResult::default();
        }
        self.suppressed_session_id = None;

        let Some(client) = self.get_or_build_client(&token, make_client) else {
            return SinkSyncResult::default();
        };
        if prefs.enabled && prefs.detect_game && !self.ensure_catalog(&client, &token, now).await {
            return SinkSyncResult::default();
        }

        if self.last_session_id.as_deref() != Some(session_id.as_str()) {
            self.last_session_id = Some(session_id.clone());
            self.last_game = None;
            self.last_music = None;
        }

        let resolved_game = if prefs.enabled && prefs.detect_game {
            let Some(hit) = self
                .resolve_game(&client, &token, snapshot, custom_games, now)
                .await
            else {
                return SinkSyncResult::default();
            };
            hit
        } else {
            None
        };
        let matched_game = resolved_game.as_ref().map(|(_, name, _, _)| name.clone());
        let want_game = resolved_game.map(|(id, name, is_app, process_stem)| PublishedKookGame {
            id,
            name,
            is_app,
            process_stem,
        });
        let want_music = if prefs.enabled && prefs.detect_music {
            Self::desired_music(snapshot.music.as_ref())
        } else {
            None
        };

        if !self
            .sync_game(&client, &token, &session_id, want_game)
            .await
        {
            return SinkSyncResult {
                matched_game,
                published_game_process: None,
                published: None,
            };
        }
        if !self
            .sync_music(&client, &token, &session_id, want_music)
            .await
        {
            return SinkSyncResult {
                matched_game,
                published_game_process: None,
                published: None,
            };
        }

        SinkSyncResult {
            matched_game,
            published_game_process: self.last_game.as_ref().map(|g| g.process_stem.clone()),
            published: self.summary(),
        }
    }

    pub(super) async fn clear(&mut self, app: &AppHandle) {
        self.clear_with(Self::auth_state(app), |tok| {
            Ok(Arc::new(KookApi::new(Some(tok.to_owned()))?))
        })
        .await;
    }

    pub(super) fn take_clear_and_reset<F>(
        &mut self,
        auth: KookAuthState,
        make_client: F,
    ) -> Option<(Arc<dyn KookClient>, String, bool, bool)>
    where
        F: FnOnce(&str) -> AppResult<Arc<dyn KookClient>>,
    {
        match auth {
            KookAuthState::LoggedOut => {
                self.reset_all();
                None
            }
            KookAuthState::Disconnected { token } => {
                if self.token.as_deref() != Some(token.as_str()) {
                    return None;
                }
                self.reset_all();
                None
            }
            KookAuthState::Ready { token, session_id } => {
                if self.token.as_deref() != Some(token.as_str()) {
                    return None;
                }
                let had_game =
                    self.last_game.take().is_some() || std::mem::take(&mut self.dirty_game);
                let had_music =
                    self.last_music.take().is_some() || std::mem::take(&mut self.dirty_music);
                let target = if self.blocked_token.as_deref() != Some(token.as_str())
                    && (had_game || had_music)
                {
                    self.get_or_build_client(&token, make_client)
                        .map(|client| (client, session_id, had_game, had_music))
                } else {
                    None
                };
                self.reset_all();
                target
            }
        }
    }

    pub(super) async fn clear_with<F>(&mut self, auth: KookAuthState, make_client: F)
    where
        F: FnOnce(&str) -> AppResult<Arc<dyn KookClient>>,
    {
        let had_game = self.last_game.take().is_some() || std::mem::take(&mut self.dirty_game);
        let had_music = self.last_music.take().is_some() || std::mem::take(&mut self.dirty_music);
        let (token, session_id) = match auth {
            KookAuthState::LoggedOut => {
                self.reset_all();
                return;
            }
            KookAuthState::Disconnected { token } => {
                self.on_disconnected(&token);
                return;
            }
            KookAuthState::Ready { token, session_id } => (token, session_id),
        };
        if self.token.as_deref() != Some(token.as_str()) {
            self.reset_all();
            self.token = Some(token);
            self.suppressed_session_id = Some(session_id);
            return;
        }
        self.suppressed_session_id = Some(session_id.clone());
        if (!had_game && !had_music) || self.blocked_token.as_deref() == Some(token.as_str()) {
            return;
        }
        let Some(client) = self.get_or_build_client(&token, make_client) else {
            return;
        };
        if had_game && let Err(e) = client.set_game_activity(0, &session_id).await {
            log::warn!("清理 KOOK 游戏动态失败：{e}");
        }
        if had_music && let Err(e) = client.clear_music_activity(&session_id).await {
            log::warn!("清理 KOOK 音乐动态失败：{e}");
        }
    }
}
