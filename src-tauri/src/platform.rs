mod kook;
mod oopz;
pub mod types;

use std::path::PathBuf;
#[cfg(windows)]
use std::sync::Arc;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::AppHandle;

pub use types::{
    Asset, Channel, ChannelKind, ChannelUnread, DmChat, DmPage, DmSent, DmUser, EmojiItem,
    EmojiSet, GatewayEvent, GuildAccess, GuildEmojis, GuildFolderEntry, History, LiveInfo, Member,
    MemberPage, MessageContext, MessageLocation, Overwrite, Page, ReadyKind, Role, UserOverwrite,
    VoiceUser,
};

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
    pub(crate) fn parse(kind: &str) -> AppResult<Self> {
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
    pub vendor: Option<Vendor>,
    pub signaling: Arc<dyn ShareSignaling>,
}

pub(crate) type UploadProgress = Box<dyn Fn(u64, u64) + Send + Sync>;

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
    async fn me(&self, state: &Mutex<AppState>) -> AppResult<Value>;

    async fn guilds(&self, state: &Mutex<AppState>) -> AppResult<Value>;

    async fn guild_folders(&self, state: &Mutex<AppState>) -> AppResult<Value>;

    async fn sort_guilds(
        &self,
        state: &Mutex<AppState>,
        folders: Vec<GuildFolderEntry>,
    ) -> AppResult<Vec<GuildFolderEntry>>;

    async fn update_guild_folder(
        &self,
        state: &Mutex<AppState>,
        folder_id: &str,
        name: &str,
        color: Option<u32>,
        folders: Vec<GuildFolderEntry>,
    ) -> AppResult<Vec<GuildFolderEntry>>;

    async fn channels(&self, state: &Mutex<AppState>, guild_id: &str) -> AppResult<Vec<Channel>>;

    async fn channel_guild(&self, state: &Mutex<AppState>, channel_id: &str) -> AppResult<String>;

    async fn guild_access(&self, state: &Mutex<AppState>, guild_id: &str)
    -> AppResult<GuildAccess>;

    async fn members(
        &self,
        state: &Mutex<AppState>,
        guild_id: &str,
        channel_id: Option<&str>,
        page: u32,
    ) -> AppResult<MemberPage>;

    async fn subscribe_members(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        start: i64,
        end: i64,
    ) -> AppResult<()>;

    async fn activate_guild(&self, state: &Mutex<AppState>, guild_id: &str) -> AppResult<Value>;

    async fn emojis(&self, state: &Mutex<AppState>) -> AppResult<EmojiSet>;

    async fn messages(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        before: Option<&str>,
        guild_id: Option<&str>,
    ) -> AppResult<History>;

    async fn messages_after(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        after: &str,
        guild_id: Option<&str>,
    ) -> AppResult<History>;

    async fn locate_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
    ) -> AppResult<Option<MessageLocation>>;

    async fn send_message(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        kind: u8,
        content: &str,
        quote: Option<&str>,
        guild_id: Option<&str>,
    ) -> AppResult<Value>;

    async fn update_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        content: &str,
        ctx: &MessageContext,
    ) -> AppResult<()>;

    async fn delete_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        ctx: &MessageContext,
    ) -> AppResult<()>;

    async fn reaction(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        emoji: &str,
        add: bool,
        ctx: &MessageContext,
    ) -> AppResult<()>;

    async fn mark_read(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        msg_id: &str,
        time: i64,
        guild_id: Option<&str>,
    ) -> AppResult<Value>;

    async fn unread(
        &self,
        state: &Mutex<AppState>,
        guild_ids: Option<&[String]>,
    ) -> AppResult<Vec<ChannelUnread>>;

    async fn conversations(&self, state: &Mutex<AppState>) -> AppResult<Value>;

    async fn dm_chats(&self, state: &Mutex<AppState>, page: u32) -> AppResult<DmPage>;

    async fn open_dm(&self, state: &Mutex<AppState>, user_id: &str) -> AppResult<DmChat>;

    async fn dm_messages(
        &self,
        state: &Mutex<AppState>,
        chat_code: &str,
        before: Option<&str>,
    ) -> AppResult<History>;

    async fn mark_dm_read(
        &self,
        state: &Mutex<AppState>,
        chat_code: &str,
        msg_id: &str,
        time: i64,
    ) -> AppResult<()>;

    async fn send_direct(
        &self,
        state: &Mutex<AppState>,
        user_id: &str,
        kind: u8,
        content: &str,
        quote: Option<&str>,
        chat_code: Option<&str>,
    ) -> AppResult<DmSent>;

    async fn update_dm_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        content: &str,
        ctx: &MessageContext,
    ) -> AppResult<()>;

    async fn delete_dm_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        ctx: &MessageContext,
    ) -> AppResult<()>;

    async fn dm_reaction(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        emoji: &str,
        add: bool,
        ctx: &MessageContext,
    ) -> AppResult<()>;

    async fn upload(
        &self,
        state: &Mutex<AppState>,
        name: String,
        bytes: Vec<u8>,
        progress: UploadProgress,
    ) -> AppResult<Asset>;

    async fn start_gateway(&self, app: AppHandle, state: &Mutex<AppState>) -> AppResult<()>;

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
        guild_id: Option<&str>,
    ) -> AppResult<()>;

    async fn voice_move(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        user_id: &str,
        from_channel_id: Option<&str>,
        guild_id: Option<&str>,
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

pub(super) fn oopz_unavailable() -> AppError {
    AppError::Other(OOPZ_UNAVAILABLE.into())
}

static KOOK: kook::KookBackend = kook::KookBackend;
static OOPZ: oopz::OopzBackend = oopz::OopzBackend;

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
    async fn oopz_backend_checks_login_and_degrades_unsupported_actions() {
        let state = Mutex::new(AppState::default());
        let b = Platform::Oopz.backend();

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
            assert!(matches!(
                b.prepare_share(&state, "c").await,
                Err(AppError::NotLoggedIn)
            ));
            assert!(matches!(
                b.prepare_watch(&state, "c").await,
                Err(AppError::NotLoggedIn)
            ));
        }
        assert_eq!(
            b.guild_mute(&state, "g", "u", MuteKind::Deafen, true)
                .await
                .unwrap_err()
                .to_string(),
            "OOPZ 暂不支持服务端关闭听筒"
        );
        assert!(matches!(
            b.guild_mute(&state, "g", "u", MuteKind::Mute, true).await,
            Err(AppError::NotLoggedIn)
        ));
        assert!(matches!(
            b.guild_mutes(&state, "g").await,
            Err(AppError::NotLoggedIn)
        ));
        assert!(matches!(
            b.voice_kick(&state, "c", "u", None).await,
            Err(AppError::NotLoggedIn)
        ));
        assert!(matches!(
            b.voice_move(&state, "c", "u", None, None).await,
            Err(AppError::NotLoggedIn)
        ));
        assert_eq!(
            b.guild_kick(&state, "g", "u")
                .await
                .unwrap_err()
                .to_string(),
            "OOPZ 暂不支持踢出服务器"
        );
        assert_eq!(
            b.guild_ban(&state, "g", "u").await.unwrap_err().to_string(),
            "OOPZ 暂不支持封禁成员"
        );
        assert!(matches!(
            b.sort_guilds(&state, Vec::new()).await,
            Err(AppError::NotLoggedIn)
        ));
        assert!(matches!(
            b.update_guild_folder(&state, "f1", "组", None, Vec::new())
                .await,
            Err(AppError::NotLoggedIn)
        ));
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
            b.voice_kick(&state, "c", "u", None).await,
            Err(AppError::NotLoggedIn)
        ));
        assert!(matches!(
            b.voice_move(&state, "c", "u", None, None).await,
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
        assert!(matches!(
            b.sort_guilds(&state, Vec::new()).await,
            Err(AppError::NotLoggedIn)
        ));
        assert!(matches!(
            b.update_guild_folder(
                &state,
                "f1",
                "组",
                None,
                vec![GuildFolderEntry {
                    id: "f1".into(),
                    name: String::new(),
                    color: None,
                    guild_ids: vec!["g1".into()],
                }]
            )
            .await,
            Err(AppError::NotLoggedIn)
        ));
        assert_eq!(
            b.system_sound_file("user-join.mp3"),
            crate::audio::effect::system_file("user-join.mp3")
        );
    }
}
