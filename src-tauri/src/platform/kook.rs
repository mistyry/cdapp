use std::path::PathBuf;
#[cfg(windows)]
use std::sync::Arc;
use std::sync::Mutex;

use tauri::AppHandle;

use super::{
    AccountGuard, AccountGuardCheck, GuildMutes, MuteKind, PlatformBackend, PreparedVoice,
    VoiceStarter,
};
#[cfg(windows)]
use super::{PreparedShare, PreparedWatch};
use crate::audio::denoise::Mode;
use crate::commands::{AppState, api_from, check_loaded, expire, lock, token_of, with_api_mutex};
use crate::error::{AppError, AppResult};
use crate::kook::api::Api;
use crate::kook::gate::Need;
#[cfg(windows)]
use crate::share::signaling::Vendor;
use crate::voice::{MicPrefs, Sink, VoiceSession};

pub(super) struct KookBackend;

struct KookVoiceStarter {
    api: Api,
    token: String,
}

impl VoiceStarter for KookVoiceStarter {
    fn still_valid(&self, state: &Mutex<AppState>) -> AppResult<()> {
        if lock(state)?.token.as_deref() != Some(self.token.as_str()) {
            return Err(AppError::NotLoggedIn);
        }
        Ok(())
    }

    fn prefetch_denoise_license(&self, mode: Mode) {
        if mode == Mode::Kook {
            spawn_license(self.api.clone());
        }
    }

    fn unauthorized_handler(&self, app: AppHandle) -> Box<dyn Fn(String) + Send + Sync> {
        let token = self.token.clone();
        Box::new(move |message| {
            use tauri::{Emitter, Manager};
            if expire(&app.state::<Mutex<AppState>>(), &token) {
                let _ = app.emit("session://expired", message);
            }
        })
    }

    fn start(
        self: Box<Self>,
        channel_id: String,
        generation: u64,
        sink: Sink,
        mic: MicPrefs,
    ) -> VoiceSession {
        crate::kook::voice::start_with(self.api, channel_id, generation, sink, mic)
    }
}

struct KookAccountGuard {
    token: String,
}

impl AccountGuardCheck for KookAccountGuard {
    fn matches(&self, state: &Mutex<AppState>) -> AppResult<bool> {
        Ok(lock(state)?.token.as_deref() == Some(self.token.as_str()))
    }
}

fn spawn_license(api: Api) {
    if crate::audio::denoise::has_license() {
        return;
    }
    tauri::async_runtime::spawn(async move {
        if let Err(e) = crate::kook::denoise_asset::ensure_license(&api).await {
            log::warn!("降噪许可获取失败：{e}");
        }
    });
}

#[async_trait::async_trait]
impl PlatformBackend for KookBackend {
    async fn golive_allowed(&self, state: &Mutex<AppState>) -> AppResult<bool> {
        api_from(state)?.golive_owned().await
    }

    async fn prepare_voice_join(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
    ) -> AppResult<PreparedVoice> {
        let api = api_from(state)?;
        check_loaded(state, &api, channel_id, Need::Connect).await?;
        let token = api.token().unwrap_or_default().to_owned();
        Ok(Box::new(KookVoiceStarter { api, token }))
    }

    fn capture_account_guard(&self, state: &Mutex<AppState>) -> AppResult<AccountGuard> {
        let token = token_of(state)?;
        Ok(Box::new(KookAccountGuard { token }))
    }

    fn prefetch_denoise_license(&self, state: &Mutex<AppState>, mode: Mode) {
        if mode == Mode::Kook
            && let Ok(api) = api_from(state)
        {
            spawn_license(api);
        }
    }

    async fn ensure_denoise_license(&self, state: &Mutex<AppState>, mode: Mode) -> AppResult<()> {
        if mode == Mode::Kook {
            let api = api_from(state)?;
            crate::kook::denoise_asset::ensure_license(&api).await?;
        }
        Ok(())
    }

    #[cfg(windows)]
    async fn prepare_share(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
    ) -> AppResult<PreparedShare> {
        let api = api_from(state)?;
        check_loaded(state, &api, channel_id, Need::Connect).await?;
        let (me, guild) = {
            let s = lock(state)?;
            let me = s.gate.me.clone().ok_or(AppError::NotLoggedIn)?;
            let guild = s
                .gate
                .guild_of(channel_id)
                .ok_or_else(|| AppError::Other("尚未取得频道信息".into()))?
                .to_owned();
            (me, guild)
        };
        let vendor = api.golive_vendor(&guild, channel_id, &me).await?;
        let vendor = Vendor::parse(&vendor)
            .ok_or_else(|| AppError::Other("当前账号分配的分享服务暂不支持".into()))?;
        Ok(PreparedShare {
            user_id: me,
            vendor,
            signaling: Arc::new(api),
        })
    }

    #[cfg(windows)]
    async fn prepare_watch(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
    ) -> AppResult<PreparedWatch> {
        let api = api_from(state)?;
        check_loaded(state, &api, channel_id, Need::Connect).await?;
        let me = lock(state)?.gate.me.clone().ok_or(AppError::NotLoggedIn)?;
        Ok(PreparedWatch {
            user_id: me,
            signaling: Arc::new(api),
        })
    }

    async fn guild_mute(
        &self,
        state: &Mutex<AppState>,
        guild_id: &str,
        user_id: &str,
        kind: MuteKind,
        on: bool,
    ) -> AppResult<()> {
        let k = match kind {
            MuteKind::Mute => 1,
            MuteKind::Deafen => 2,
        };
        let (guild_id, user_id) = (guild_id.to_owned(), user_id.to_owned());
        with_api_mutex(state, move |a| async move {
            a.guild_mute(&guild_id, &user_id, k, on).await
        })
        .await
    }

    async fn guild_mutes(&self, state: &Mutex<AppState>, guild_id: &str) -> AppResult<GuildMutes> {
        let guild_id = guild_id.to_owned();
        with_api_mutex(state, move |a| async move {
            let (mute, deafen) = a.guild_mutes(&guild_id).await?;
            Ok(GuildMutes { mute, deafen })
        })
        .await
    }

    async fn voice_kick(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        user_id: &str,
    ) -> AppResult<()> {
        let (channel_id, user_id) = (channel_id.to_owned(), user_id.to_owned());
        with_api_mutex(state, move |a| async move {
            a.voice_kick(&channel_id, &user_id).await
        })
        .await
    }

    async fn voice_move(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        user_id: &str,
    ) -> AppResult<()> {
        let (channel_id, user_id) = (channel_id.to_owned(), user_id.to_owned());
        with_api_mutex(state, move |a| async move {
            a.voice_move(&channel_id, &user_id).await
        })
        .await
    }

    async fn guild_kick(
        &self,
        state: &Mutex<AppState>,
        guild_id: &str,
        user_id: &str,
    ) -> AppResult<()> {
        let (guild_id, user_id) = (guild_id.to_owned(), user_id.to_owned());
        with_api_mutex(state, move |a| async move {
            a.guild_kick(&guild_id, &user_id).await
        })
        .await
    }

    async fn guild_ban(
        &self,
        state: &Mutex<AppState>,
        guild_id: &str,
        user_id: &str,
    ) -> AppResult<()> {
        let (guild_id, user_id) = (guild_id.to_owned(), user_id.to_owned());
        with_api_mutex(state, move |a| async move {
            a.guild_ban(&guild_id, &user_id).await
        })
        .await
    }

    fn system_sound_file(&self, name: &str) -> Option<PathBuf> {
        crate::audio::effect::system_file(name)
    }

    async fn item_sound_file(&self, item: u64) -> AppResult<Option<PathBuf>> {
        let api = Api::new(None)?;
        Ok(crate::kook::sound::item_sound(&api, item).await)
    }
}
