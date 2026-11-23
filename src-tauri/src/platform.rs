mod kook;

use std::path::PathBuf;
#[cfg(windows)]
use std::sync::Arc;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

use crate::audio::denoise::Mode;
use crate::commands::AppState;
use crate::error::{AppError, AppResult};
#[cfg(windows)]
use crate::share::signaling::{ShareSignaling, Vendor};
use crate::voice::{MicPrefs, Sink, VoiceSession};

const OOPZ_UNAVAILABLE: &str = "OOPZ 暂未接入";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    #[default]
    Kook,
    Oopz,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MuteKind {
    Mute,
    Deafen,
}

impl MuteKind {
    /// # Errors
    ///
    /// 类型字符串无法识别时返回错误。
    pub fn parse(kind: &str) -> AppResult<Self> {
        match kind {
            "mute" => Ok(Self::Mute),
            "deafen" => Ok(Self::Deafen),
            _ => Err(AppError::Other("未知的类型".into())),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GuildMutes {
    pub mute: Vec<String>,
    pub deafen: Vec<String>,
}

#[cfg(windows)]
pub struct PreparedShare {
    pub user_id: String,
    pub vendor: Vendor,
    pub signaling: Arc<dyn ShareSignaling>,
}

#[cfg(windows)]
pub struct PreparedWatch {
    pub user_id: String,
    pub signaling: Arc<dyn ShareSignaling>,
}

pub(crate) trait VoiceStarter: Send {
    fn still_valid(&self, state: &Mutex<AppState>) -> AppResult<()>;
    fn prefetch_denoise_license(&self, mode: Mode);
    fn unauthorized_handler(&self, app: AppHandle) -> Box<dyn Fn(String) + Send + Sync>;
    fn start(
        self: Box<Self>,
        channel_id: String,
        generation: u64,
        sink: Sink,
        mic: MicPrefs,
    ) -> VoiceSession;
}

pub(crate) type PreparedVoice = Box<dyn VoiceStarter>;

pub(crate) trait AccountGuardCheck: Send + Sync {
    fn matches(&self, state: &Mutex<AppState>) -> AppResult<bool>;
}

pub(crate) type AccountGuard = Box<dyn AccountGuardCheck>;

#[async_trait::async_trait]
pub(crate) trait PlatformBackend: Send + Sync {
    async fn golive_allowed(&self, state: &Mutex<AppState>) -> AppResult<bool>;

    async fn prepare_voice_join(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
    ) -> AppResult<PreparedVoice>;

    fn capture_account_guard(&self, state: &Mutex<AppState>) -> AppResult<AccountGuard>;

    fn prefetch_denoise_license(&self, state: &Mutex<AppState>, mode: Mode);

    async fn ensure_denoise_license(&self, state: &Mutex<AppState>, mode: Mode) -> AppResult<()>;

    #[cfg(windows)]
    async fn prepare_share(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
    ) -> AppResult<PreparedShare>;

    #[cfg(windows)]
    async fn prepare_watch(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
    ) -> AppResult<PreparedWatch>;

    async fn guild_mute(
        &self,
        state: &Mutex<AppState>,
        guild_id: &str,
        user_id: &str,
        kind: MuteKind,
        on: bool,
    ) -> AppResult<()>;

    async fn guild_mutes(&self, state: &Mutex<AppState>, guild_id: &str) -> AppResult<GuildMutes>;

    async fn voice_kick(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        user_id: &str,
    ) -> AppResult<()>;

    async fn voice_move(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        user_id: &str,
    ) -> AppResult<()>;

    async fn guild_kick(
        &self,
        state: &Mutex<AppState>,
        guild_id: &str,
        user_id: &str,
    ) -> AppResult<()>;

    async fn guild_ban(
        &self,
        state: &Mutex<AppState>,
        guild_id: &str,
        user_id: &str,
    ) -> AppResult<()>;

    fn system_sound_file(&self, name: &str) -> Option<PathBuf>;

    async fn item_sound_file(&self, item: u64) -> AppResult<Option<PathBuf>>;
}

fn oopz_unavailable() -> AppError {
    AppError::Other(OOPZ_UNAVAILABLE.into())
}

struct OopzBackend;

#[async_trait::async_trait]
impl PlatformBackend for OopzBackend {
    async fn golive_allowed(&self, _state: &Mutex<AppState>) -> AppResult<bool> {
        Err(oopz_unavailable())
    }

    async fn prepare_voice_join(
        &self,
        _state: &Mutex<AppState>,
        _channel_id: &str,
    ) -> AppResult<PreparedVoice> {
        Err(oopz_unavailable())
    }

    fn capture_account_guard(&self, _state: &Mutex<AppState>) -> AppResult<AccountGuard> {
        Err(oopz_unavailable())
    }

    fn prefetch_denoise_license(&self, _state: &Mutex<AppState>, _mode: Mode) {}

    async fn ensure_denoise_license(&self, _state: &Mutex<AppState>, mode: Mode) -> AppResult<()> {
        if mode == Mode::Rnnoise {
            return Ok(());
        }
        Err(oopz_unavailable())
    }

    #[cfg(windows)]
    async fn prepare_share(
        &self,
        _state: &Mutex<AppState>,
        _channel_id: &str,
    ) -> AppResult<PreparedShare> {
        Err(oopz_unavailable())
    }

    #[cfg(windows)]
    async fn prepare_watch(
        &self,
        _state: &Mutex<AppState>,
        _channel_id: &str,
    ) -> AppResult<PreparedWatch> {
        Err(oopz_unavailable())
    }

    async fn guild_mute(
        &self,
        _state: &Mutex<AppState>,
        _guild_id: &str,
        _user_id: &str,
        _kind: MuteKind,
        _on: bool,
    ) -> AppResult<()> {
        Err(oopz_unavailable())
    }

    async fn guild_mutes(
        &self,
        _state: &Mutex<AppState>,
        _guild_id: &str,
    ) -> AppResult<GuildMutes> {
        Err(oopz_unavailable())
    }

    async fn voice_kick(
        &self,
        _state: &Mutex<AppState>,
        _channel_id: &str,
        _user_id: &str,
    ) -> AppResult<()> {
        Err(oopz_unavailable())
    }

    async fn voice_move(
        &self,
        _state: &Mutex<AppState>,
        _channel_id: &str,
        _user_id: &str,
    ) -> AppResult<()> {
        Err(oopz_unavailable())
    }

    async fn guild_kick(
        &self,
        _state: &Mutex<AppState>,
        _guild_id: &str,
        _user_id: &str,
    ) -> AppResult<()> {
        Err(oopz_unavailable())
    }

    async fn guild_ban(
        &self,
        _state: &Mutex<AppState>,
        _guild_id: &str,
        _user_id: &str,
    ) -> AppResult<()> {
        Err(oopz_unavailable())
    }

    fn system_sound_file(&self, name: &str) -> Option<PathBuf> {
        crate::audio::effect::system_file(name)
    }

    async fn item_sound_file(&self, _item: u64) -> AppResult<Option<PathBuf>> {
        Ok(None)
    }
}

static KOOK: kook::KookBackend = kook::KookBackend;
static OOPZ: OopzBackend = OopzBackend;

impl Platform {
    #[must_use]
    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Kook => "kook",
            Self::Oopz => "oopz",
        }
    }

    #[must_use]
    pub(crate) fn backend(self) -> &'static dyn PlatformBackend {
        match self {
            Self::Kook => &KOOK,
            Self::Oopz => &OOPZ,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_defaults_to_kook_and_serializes_snake_case() {
        assert_eq!(Platform::default(), Platform::Kook);
        assert_eq!(Platform::Kook.key(), "kook");
        assert_eq!(Platform::Oopz.key(), "oopz");
        assert_eq!(serde_json::to_string(&Platform::Kook).unwrap(), "\"kook\"");
        assert_eq!(serde_json::to_string(&Platform::Oopz).unwrap(), "\"oopz\"");
        assert_eq!(
            serde_json::from_str::<Platform>("\"oopz\"").unwrap(),
            Platform::Oopz
        );
    }

    #[test]
    fn mute_kind_parses_known_values() {
        assert_eq!(MuteKind::parse("mute").unwrap(), MuteKind::Mute);
        assert_eq!(MuteKind::parse("deafen").unwrap(), MuteKind::Deafen);
        assert_eq!(
            MuteKind::parse("other").unwrap_err().to_string(),
            "未知的类型"
        );
    }

    #[tokio::test]
    async fn oopz_backend_dispatches_placeholders_and_allows_rnnoise() {
        let state = Mutex::new(AppState::default());
        let b = Platform::Oopz.backend();

        assert_eq!(
            b.golive_allowed(&state).await.unwrap_err().to_string(),
            OOPZ_UNAVAILABLE
        );
        assert_eq!(
            b.prepare_voice_join(&state, "c")
                .await
                .err()
                .unwrap()
                .to_string(),
            OOPZ_UNAVAILABLE
        );
        assert_eq!(
            b.capture_account_guard(&state).err().unwrap().to_string(),
            OOPZ_UNAVAILABLE
        );
        b.prefetch_denoise_license(&state, Mode::Kook);
        b.ensure_denoise_license(&state, Mode::Rnnoise)
            .await
            .unwrap();
        assert_eq!(
            b.ensure_denoise_license(&state, Mode::Kook)
                .await
                .unwrap_err()
                .to_string(),
            OOPZ_UNAVAILABLE
        );
        #[cfg(windows)]
        {
            assert_eq!(
                b.prepare_share(&state, "c")
                    .await
                    .err()
                    .unwrap()
                    .to_string(),
                OOPZ_UNAVAILABLE
            );
            assert_eq!(
                b.prepare_watch(&state, "c")
                    .await
                    .err()
                    .unwrap()
                    .to_string(),
                OOPZ_UNAVAILABLE
            );
        }
        assert_eq!(
            b.guild_mute(&state, "g", "u", MuteKind::Mute, true)
                .await
                .unwrap_err()
                .to_string(),
            OOPZ_UNAVAILABLE
        );
        assert_eq!(
            b.guild_mutes(&state, "g").await.unwrap_err().to_string(),
            OOPZ_UNAVAILABLE
        );
        assert_eq!(
            b.voice_kick(&state, "c", "u")
                .await
                .unwrap_err()
                .to_string(),
            OOPZ_UNAVAILABLE
        );
        assert_eq!(
            b.voice_move(&state, "c", "u")
                .await
                .unwrap_err()
                .to_string(),
            OOPZ_UNAVAILABLE
        );
        assert_eq!(
            b.guild_kick(&state, "g", "u")
                .await
                .unwrap_err()
                .to_string(),
            OOPZ_UNAVAILABLE
        );
        assert_eq!(
            b.guild_ban(&state, "g", "u").await.unwrap_err().to_string(),
            OOPZ_UNAVAILABLE
        );
        assert_eq!(b.item_sound_file(10148).await.unwrap(), None);
        assert_eq!(
            b.system_sound_file("user-join.mp3"),
            crate::audio::effect::system_file("user-join.mp3")
        );
    }

    #[tokio::test]
    async fn kook_backend_allows_rnnoise_without_login_and_checks_login_otherwise() {
        let state = Mutex::new(AppState::default());
        let b = Platform::Kook.backend();

        b.ensure_denoise_license(&state, Mode::Rnnoise)
            .await
            .unwrap();
        assert!(matches!(
            b.ensure_denoise_license(&state, Mode::Kook).await,
            Err(AppError::NotLoggedIn)
        ));
        assert!(matches!(
            b.golive_allowed(&state).await,
            Err(AppError::NotLoggedIn)
        ));
        assert!(matches!(
            b.prepare_voice_join(&state, "c").await,
            Err(AppError::NotLoggedIn)
        ));
        assert!(matches!(
            b.capture_account_guard(&state),
            Err(AppError::NotLoggedIn)
        ));
        #[cfg(windows)]
        {
            assert!(matches!(
                b.prepare_share(&state, "c").await,
                Err(AppError::NotLoggedIn)
            ));
            assert!(matches!(
                b.prepare_watch(&state, "c").await,
                Err(AppError::NotLoggedIn)
            ));
        }
        assert!(matches!(
            b.guild_mute(&state, "g", "u", MuteKind::Mute, true).await,
            Err(AppError::NotLoggedIn)
        ));
        assert!(matches!(
            b.guild_mutes(&state, "g").await,
            Err(AppError::NotLoggedIn)
        ));
        assert!(matches!(
            b.voice_kick(&state, "c", "u").await,
            Err(AppError::NotLoggedIn)
        ));
        assert!(matches!(
            b.voice_move(&state, "c", "u").await,
            Err(AppError::NotLoggedIn)
        ));
        assert!(matches!(
            b.guild_kick(&state, "g", "u").await,
            Err(AppError::NotLoggedIn)
        ));
        assert!(matches!(
            b.guild_ban(&state, "g", "u").await,
            Err(AppError::NotLoggedIn)
        ));
        assert_eq!(
            b.system_sound_file("user-join.mp3"),
            crate::audio::effect::system_file("user-join.mp3")
        );
    }
}
