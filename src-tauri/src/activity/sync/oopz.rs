mod client;

use std::cmp::Reverse;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use tauri::{AppHandle, Manager};

pub(super) use self::client::OopzClient;
use super::{CATALOG_RETRY_COOLDOWN, SinkSyncResult};
use crate::activity::catalog::OopzGameCatalog;
use crate::activity::collector::SystemSnapshot;
use crate::activity::store::{ActivityPrefs, CustomActivityRule};
use crate::commands::AppState;
use crate::error::{AppError, AppResult};
use crate::oopz::api::OopzApi;
use crate::oopz::crypto::decrypt_system_settings;

const OOPZ_SONG_MIN_INTERVAL: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OopzCreds {
    pub api_host: String,
    pub uid: String,
    pub signature: String,
    pub device_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum OopzPublished {
    None,
    Game {
        id: Option<i64>,
        name: String,
        process_stem: String,
    },
    Music {
        player: String,
        song: String,
    },
}

impl OopzPublished {
    fn same_payload(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::None, Self::None) => true,
            (
                Self::Game {
                    id: a, name: an, ..
                },
                Self::Game {
                    id: b, name: bn, ..
                },
            ) => a == b && an == bn,
            (
                Self::Music {
                    player: ap,
                    song: asg,
                },
                Self::Music {
                    player: bp,
                    song: bsg,
                },
            ) => ap == bp && asg == bsg,
            _ => false,
        }
    }

    fn game_process(&self) -> Option<&str> {
        match self {
            Self::Game { process_stem, .. } => Some(process_stem.as_str()),
            Self::None | Self::Music { .. } => None,
        }
    }
}

#[derive(Default)]
pub(crate) struct OopzSink {
    creds: Option<OopzCreds>,
    client: Option<Arc<dyn OopzClient>>,
    suppressed_sig: Option<String>,
    blocked_creds: Option<(String, String)>,
    catalog: OopzGameCatalog,
    last_catalog_try: Option<Instant>,
    published: Option<OopzPublished>,
    last_song_sent_at: Option<Instant>,
    dirty_active: bool,
}

impl OopzSink {
    fn creds(app: &AppHandle) -> Option<OopzCreds> {
        let state = app.state::<Mutex<AppState>>();
        let s = state.lock().ok()?;
        let cred = &s.oopz.as_ref()?.cred;
        Some(OopzCreds {
            api_host: cred.api_host.clone(),
            uid: cred.uid.clone(),
            signature: cred.signature.clone(),
            device_id: cred.device_id.clone(),
        })
    }

    fn build_api(creds: &OopzCreds) -> AppResult<Arc<dyn OopzClient>> {
        let api = OopzApi::with_auth(
            &creds.api_host,
            creds.uid.clone(),
            creds.signature.clone(),
            creds.device_id.clone(),
        )?;
        Ok(Arc::new(api))
    }

    pub(crate) fn catalog_snapshot(&self) -> OopzGameCatalog {
        self.catalog.clone()
    }

    pub(super) fn reset_all(&mut self) {
        self.creds = None;
        self.client = None;
        self.suppressed_sig = None;
        self.blocked_creds = None;
        self.catalog = OopzGameCatalog::default();
        self.last_catalog_try = None;
        self.published = None;
        self.last_song_sent_at = None;
        self.dirty_active = false;
    }

    fn trip_unauthorized(&mut self, creds: &OopzCreds, err: &str) {
        log::warn!("OOPZ 动态上报凭据失效：{err}");
        self.blocked_creds = Some((creds.uid.clone(), creds.signature.clone()));
        self.client = None;
        self.published = None;
        self.dirty_active = false;
    }

    fn get_or_build_client<F>(
        &mut self,
        creds: &OopzCreds,
        make_client: F,
    ) -> Option<Arc<dyn OopzClient>>
    where
        F: FnOnce(&OopzCreds) -> AppResult<Arc<dyn OopzClient>>,
    {
        if let Some(c) = &self.client {
            return Some(Arc::clone(c));
        }
        let built = make_client(creds).ok()?;
        self.client = Some(Arc::clone(&built));
        Some(built)
    }

    async fn ensure_catalog(
        &mut self,
        client: &Arc<dyn OopzClient>,
        creds: &OopzCreds,
        now: Instant,
    ) -> bool {
        if !self.catalog.is_empty() {
            return true;
        }
        if self
            .last_catalog_try
            .is_some_and(|t| now.saturating_duration_since(t) < CATALOG_RETRY_COOLDOWN)
        {
            return true;
        }
        self.last_catalog_try = Some(now);
        match client.general_settings().await {
            Ok(data) => {
                let Some(ct) = data.get("systemSettings").and_then(Value::as_str) else {
                    return true;
                };
                match decrypt_system_settings(ct) {
                    Ok(sys) => {
                        if let Some(url) = sys.get("gameJson").and_then(Value::as_str) {
                            match client.public_cdn_json(url).await {
                                Ok(raw) => {
                                    self.catalog = OopzGameCatalog::from_raw(&raw);
                                    log::info!("已加载 OOPZ 游戏目录");
                                }
                                Err(e) => log::warn!("下载 OOPZ 游戏目录失败：{e}"),
                            }
                        }
                    }
                    Err(e) => log::warn!("解密 OOPZ 系统配置失败：{e}"),
                }
                true
            }
            Err(AppError::Unauthorized(m)) => {
                self.trip_unauthorized(creds, &m);
                false
            }
            Err(e) => {
                log::warn!("获取 OOPZ 系统配置失败：{e}");
                true
            }
        }
    }

    fn match_custom_rule<'a>(
        custom_games: &'a [CustomActivityRule],
        snapshot: &SystemSnapshot,
    ) -> Option<&'a CustomActivityRule> {
        custom_games
            .iter()
            .filter(|rule| {
                !rule.hidden
                    && snapshot
                        .processes
                        .iter()
                        .any(|p| p.has_visible_window && p.stem_lower == rule.process_name)
            })
            .min_by_key(|rule| (Reverse(rule.updated_at), rule.process_name.as_str()))
    }

    fn summary(&self) -> Option<String> {
        match self.published.as_ref()? {
            OopzPublished::None => None,
            OopzPublished::Game { name, .. } => Some(format!("正在玩 {name}")),
            OopzPublished::Music { player, song } => {
                let text = if song.is_empty() { player } else { song };
                Some(format!("正在听 {text}"))
            }
        }
    }

    pub(super) async fn sync(
        &mut self,
        app: &AppHandle,
        prefs: ActivityPrefs,
        local_custom_games: &[CustomActivityRule],
        cloud_custom_games: &[CustomActivityRule],
        snapshot: &SystemSnapshot,
        now: Instant,
    ) -> SinkSyncResult {
        self.sync_with(
            Self::creds(app),
            prefs,
            local_custom_games,
            cloud_custom_games,
            snapshot,
            now,
            Self::build_api,
        )
        .await
    }

    async fn publish_want(
        &mut self,
        client: &Arc<dyn OopzClient>,
        creds: &OopzCreds,
        want: OopzPublished,
        now: Instant,
    ) -> bool {
        if self
            .published
            .as_ref()
            .is_some_and(|p| p.same_payload(&want))
        {
            self.published = Some(want);
            return true;
        }
        if matches!(want, OopzPublished::Music { .. })
            && matches!(self.published, Some(OopzPublished::Music { .. }))
            && self
                .last_song_sent_at
                .is_some_and(|t| now.saturating_duration_since(t) < OOPZ_SONG_MIN_INTERVAL)
        {
            return true;
        }
        match &want {
            OopzPublished::Game { id, name, .. } => {
                self.dirty_active = true;
                let res = client.save_playing_state(name, *id, "", "", "GAME").await;
                self.dirty_active = false;
                match res {
                    Ok(()) => self.published = Some(want),
                    Err(AppError::Unauthorized(m)) => {
                        self.trip_unauthorized(creds, &m);
                        return false;
                    }
                    Err(e) => log::warn!("上报 OOPZ 游戏动态失败：{e}"),
                }
            }
            OopzPublished::Music { player, song } => {
                self.dirty_active = true;
                let res = client
                    .save_playing_state("", None, player, song, "MUSIC")
                    .await;
                self.dirty_active = false;
                match res {
                    Ok(()) => {
                        self.published = Some(want);
                        self.last_song_sent_at = Some(now);
                    }
                    Err(AppError::Unauthorized(m)) => {
                        self.trip_unauthorized(creds, &m);
                        return false;
                    }
                    Err(e) => log::warn!("上报 OOPZ 音乐动态失败：{e}"),
                }
            }
            OopzPublished::None => {
                let had_active = matches!(
                    self.published,
                    Some(OopzPublished::Game { .. } | OopzPublished::Music { .. })
                );
                if had_active {
                    match client.save_playing_state("", None, "", "", "GAME").await {
                        Ok(()) => self.published = Some(OopzPublished::None),
                        Err(AppError::Unauthorized(m)) => {
                            self.trip_unauthorized(creds, &m);
                            return false;
                        }
                        Err(e) => log::warn!("清空 OOPZ 动态失败：{e}"),
                    }
                } else {
                    self.published = Some(OopzPublished::None);
                }
            }
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) async fn sync_with<F>(
        &mut self,
        creds: Option<OopzCreds>,
        prefs: ActivityPrefs,
        local_custom_games: &[CustomActivityRule],
        cloud_custom_games: &[CustomActivityRule],
        snapshot: &SystemSnapshot,
        now: Instant,
        make_client: F,
    ) -> SinkSyncResult
    where
        F: FnOnce(&OopzCreds) -> AppResult<Arc<dyn OopzClient>>,
    {
        let Some(creds) = creds else {
            self.reset_all();
            return SinkSyncResult::default();
        };
        let identity_changed = self
            .creds
            .as_ref()
            .is_none_or(|c| c.uid != creds.uid || c.signature != creds.signature);
        if identity_changed {
            self.reset_all();
            self.creds = Some(creds.clone());
        } else if self.creds.as_ref() != Some(&creds) {
            self.client = None;
            self.creds = Some(creds.clone());
        }

        if self
            .blocked_creds
            .as_ref()
            .is_some_and(|(u, s)| u == &creds.uid && s == &creds.signature)
            || self.suppressed_sig.as_deref() == Some(creds.signature.as_str())
        {
            return SinkSyncResult::default();
        }
        self.suppressed_sig = None;

        let Some(client) = self.get_or_build_client(&creds, make_client) else {
            return SinkSyncResult::default();
        };
        if prefs.enabled && prefs.detect_game && !self.ensure_catalog(&client, &creds, now).await {
            return SinkSyncResult::default();
        }

        let resolved_game = if prefs.enabled && prefs.detect_game {
            if let Some(rule) = Self::match_custom_rule(local_custom_games, snapshot) {
                Some((None, rule.display_name.clone(), rule.process_name.clone()))
            } else if let Some(rule) = Self::match_custom_rule(cloud_custom_games, snapshot) {
                Some((None, rule.display_name.clone(), rule.process_name.clone()))
            } else {
                self.catalog
                    .match_process_with_proc(&snapshot.processes)
                    .map(|(g, p)| (Some(g.id), g.name.clone(), p.stem_lower.clone()))
            }
        } else {
            None
        };
        let matched_game = resolved_game.as_ref().map(|(_, name, _)| name.clone());
        let want = if !prefs.enabled {
            OopzPublished::None
        } else if let Some((id, name, process_stem)) = resolved_game {
            OopzPublished::Game {
                id,
                name,
                process_stem,
            }
        } else if prefs.detect_music
            && let Some(music) = &snapshot.music
        {
            let song: String = music.title.trim().chars().take(30).collect();
            OopzPublished::Music {
                player: music.player.oopz_music_state().to_owned(),
                song,
            }
        } else {
            OopzPublished::None
        };

        if !self.publish_want(&client, &creds, want, now).await {
            return SinkSyncResult {
                matched_game,
                published_game_process: None,
                published: None,
            };
        }

        SinkSyncResult {
            matched_game,
            published_game_process: self
                .published
                .as_ref()
                .and_then(OopzPublished::game_process)
                .map(str::to_owned),
            published: self.summary(),
        }
    }

    pub(super) async fn clear(&mut self, app: &AppHandle) {
        self.clear_with(Self::creds(app), Self::build_api).await;
    }

    pub(super) async fn clear_with<F>(&mut self, creds: Option<OopzCreds>, make_client: F)
    where
        F: FnOnce(&OopzCreds) -> AppResult<Arc<dyn OopzClient>>,
    {
        let had_active = matches!(
            self.published.take(),
            Some(OopzPublished::Game { .. } | OopzPublished::Music { .. })
        ) || std::mem::take(&mut self.dirty_active);
        let Some(creds) = creds else {
            self.reset_all();
            return;
        };
        if self
            .creds
            .as_ref()
            .is_none_or(|c| c.uid != creds.uid || c.signature != creds.signature)
        {
            self.reset_all();
            self.suppressed_sig = Some(creds.signature.clone());
            self.creds = Some(creds);
            return;
        }
        if self.creds.as_ref() != Some(&creds) {
            self.client = None;
            self.creds = Some(creds.clone());
        }
        self.suppressed_sig = Some(creds.signature.clone());
        if !had_active
            || self
                .blocked_creds
                .as_ref()
                .is_some_and(|(u, s)| u == &creds.uid && s == &creds.signature)
        {
            return;
        }
        let Some(client) = self.get_or_build_client(&creds, make_client) else {
            return;
        };
        if let Err(e) = client.save_playing_state("", None, "", "", "GAME").await {
            log::warn!("清理 OOPZ 动态失败：{e}");
        }
    }
}
