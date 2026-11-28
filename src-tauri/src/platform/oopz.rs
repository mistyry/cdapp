mod dm;
#[cfg(test)]
mod dm_tests;
mod folders;
mod gateway;
mod guild;
#[cfg(test)]
mod guild_tests;
mod hydrate;
mod message;
mod meta;
mod parse;
mod profile;
#[cfg(test)]
mod profile_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_hydrate;
mod voice;

use std::path::PathBuf;
use std::sync::Mutex;

use serde_json::Value;
use tauri::{AppHandle, Manager};

use super::{
    AccountGuard, AccountGuardCheck, Asset, Channel, ChannelUnread, DmChat, DmPage, DmSent,
    EmojiSet, GuildAccess, GuildFolderEntry, GuildMutes, History, MemberPage, MessageContext,
    MessageLocation, MuteKind, Platform, PlatformBackend, PreparedVoice, UploadProgress,
    UserProfile, VoiceStarter,
};
#[cfg(windows)]
use super::{PreparedShare, PreparedWatch};
use crate::commands::{AppState, emit_session_expired, expire_oopz, lock, stop_voice_for};
use crate::error::{AppError, AppResult};
use crate::oopz::voice::{OopzVoiceContext, start_with as start_oopz_voice};
use crate::voice::{MicPrefs, Sink, VoiceSession};

pub(super) struct OopzBackend;

struct OopzAccountGuard {
    uid: String,
    signature: String,
}

impl AccountGuardCheck for OopzAccountGuard {
    fn matches(&self, state: &Mutex<AppState>) -> AppResult<bool> {
        Ok(lock(state)?
            .oopz
            .as_ref()
            .is_some_and(|o| o.cred.uid == self.uid && o.cred.signature == self.signature))
    }
}

struct OopzVoiceStarter {
    ctx: OopzVoiceContext,
    signature: String,
}

impl VoiceStarter for OopzVoiceStarter {
    fn still_valid(&self, state: &Mutex<AppState>) -> AppResult<()> {
        let s = lock(state)?;
        let cred = &s.oopz.as_ref().ok_or(AppError::NotLoggedIn)?.cred;
        if cred.uid != self.ctx.self_uid || cred.signature != self.signature {
            return Err(AppError::Unauthorized("登录状态已变更".into()));
        }
        Ok(())
    }

    fn unauthorized_handler(&self, app: AppHandle) -> Box<dyn Fn(String) + Send + Sync> {
        let uid = self.ctx.self_uid.clone();
        let sig = self.signature.clone();
        Box::new(move |msg| {
            if !expire_oopz(&app.state::<Mutex<AppState>>(), &uid, &sig) {
                return;
            }
            stop_voice_for(&app, Some(Platform::Oopz));
            let _ = emit_session_expired(&app, Platform::Oopz, msg);
        })
    }

    fn start(
        self: Box<Self>,
        _channel_id: String,
        generation: u64,
        sink: Sink,
        mic: MicPrefs,
    ) -> VoiceSession {
        start_oopz_voice(self.ctx, generation, sink, mic)
    }
}

#[async_trait::async_trait]
impl PlatformBackend for OopzBackend {
    async fn me(&self, state: &Mutex<AppState>) -> AppResult<Value> {
        guild::me(state).await
    }

    async fn guilds(&self, state: &Mutex<AppState>) -> AppResult<Value> {
        guild::guilds(state).await
    }

    async fn guild_folders(&self, state: &Mutex<AppState>) -> AppResult<Value> {
        guild::guild_folders(state)
    }

    async fn sort_guilds(
        &self,
        state: &Mutex<AppState>,
        folders: Vec<GuildFolderEntry>,
    ) -> AppResult<Vec<GuildFolderEntry>> {
        folders::sort_guilds(state, folders).await
    }

    async fn update_guild_folder(
        &self,
        state: &Mutex<AppState>,
        folder_id: &str,
        name: &str,
        _color: Option<u32>,
        folders: Vec<GuildFolderEntry>,
    ) -> AppResult<Vec<GuildFolderEntry>> {
        folders::update_guild_folder(state, folder_id, name, folders).await
    }

    async fn channels(&self, state: &Mutex<AppState>, guild_id: &str) -> AppResult<Vec<Channel>> {
        guild::channels(state, guild_id).await
    }

    async fn channel_guild(&self, state: &Mutex<AppState>, channel_id: &str) -> AppResult<String> {
        guild::channel_guild(state, channel_id).await
    }

    async fn guild_access(
        &self,
        state: &Mutex<AppState>,
        guild_id: &str,
    ) -> AppResult<GuildAccess> {
        guild::guild_access(state, guild_id).await
    }

    async fn members(
        &self,
        state: &Mutex<AppState>,
        guild_id: &str,
        _channel_id: Option<&str>,
        page: u32,
    ) -> AppResult<MemberPage> {
        guild::members(state, guild_id, page).await
    }

    async fn user_profile(
        &self,
        state: &Mutex<AppState>,
        user_id: &str,
        guild_id: Option<&str>,
    ) -> AppResult<UserProfile> {
        profile::user_profile(state, user_id, guild_id).await
    }

    async fn subscribe_members(
        &self,
        state: &Mutex<AppState>,
        _channel_id: &str,
        _start: i64,
        _end: i64,
    ) -> AppResult<()> {
        guild::subscribe_members(state)
    }

    async fn activate_guild(&self, state: &Mutex<AppState>, guild_id: &str) -> AppResult<Value> {
        guild::activate_guild(state, guild_id).await
    }

    async fn emojis(&self, state: &Mutex<AppState>) -> AppResult<EmojiSet> {
        guild::emojis(state)
    }

    async fn messages(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        before: Option<&str>,
        guild_id: Option<&str>,
    ) -> AppResult<History> {
        message::messages(state, channel_id, before, guild_id).await
    }

    async fn messages_after(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        after: &str,
        guild_id: Option<&str>,
    ) -> AppResult<History> {
        message::messages_after(state, channel_id, after, guild_id).await
    }

    async fn locate_message(
        &self,
        state: &Mutex<AppState>,
        _msg_id: &str,
    ) -> AppResult<Option<MessageLocation>> {
        message::locate_message(state)
    }

    async fn send_message(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        kind: u8,
        content: &str,
        quote: Option<&str>,
        guild_id: Option<&str>,
    ) -> AppResult<Value> {
        message::send_message(state, channel_id, kind, content, quote, guild_id).await
    }

    async fn update_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        content: &str,
        ctx: &MessageContext,
    ) -> AppResult<()> {
        message::update_message(state, msg_id, content, ctx).await
    }

    async fn delete_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        ctx: &MessageContext,
    ) -> AppResult<()> {
        message::delete_message(state, msg_id, ctx).await
    }

    async fn reaction(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        emoji: &str,
        add: bool,
        ctx: &MessageContext,
    ) -> AppResult<()> {
        message::reaction(state, msg_id, emoji, add, ctx).await
    }

    async fn mark_read(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        msg_id: &str,
        _time: i64,
        guild_id: Option<&str>,
    ) -> AppResult<Value> {
        message::mark_read(state, channel_id, msg_id, guild_id).await
    }

    async fn unread(
        &self,
        state: &Mutex<AppState>,
        guild_ids: Option<&[String]>,
    ) -> AppResult<Vec<ChannelUnread>> {
        guild::unread(state, guild_ids).await
    }

    async fn conversations(&self, state: &Mutex<AppState>) -> AppResult<Value> {
        dm::conversations(state).await
    }

    async fn dm_chats(&self, state: &Mutex<AppState>, _page: u32) -> AppResult<DmPage> {
        dm::dm_chats(state).await
    }

    async fn open_dm(&self, state: &Mutex<AppState>, user_id: &str) -> AppResult<DmChat> {
        dm::open_dm(state, user_id).await
    }

    async fn dm_messages(
        &self,
        state: &Mutex<AppState>,
        chat_code: &str,
        before: Option<&str>,
    ) -> AppResult<History> {
        dm::dm_messages(state, chat_code, before).await
    }

    async fn mark_dm_read(
        &self,
        state: &Mutex<AppState>,
        chat_code: &str,
        msg_id: &str,
        _time: i64,
    ) -> AppResult<()> {
        dm::mark_dm_read(state, chat_code, msg_id).await
    }

    async fn send_direct(
        &self,
        state: &Mutex<AppState>,
        user_id: &str,
        kind: u8,
        content: &str,
        quote: Option<&str>,
        chat_code: Option<&str>,
    ) -> AppResult<DmSent> {
        dm::send_direct(state, user_id, kind, content, quote, chat_code).await
    }

    async fn update_dm_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        content: &str,
        ctx: &MessageContext,
    ) -> AppResult<()> {
        dm::update_dm_message(state, msg_id, content, ctx).await
    }

    async fn delete_dm_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        ctx: &MessageContext,
    ) -> AppResult<()> {
        dm::delete_dm_message(state, msg_id, ctx).await
    }

    async fn dm_reaction(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        emoji: &str,
        add: bool,
        ctx: &MessageContext,
    ) -> AppResult<()> {
        dm::dm_reaction(state, msg_id, emoji, add, ctx).await
    }

    async fn upload(
        &self,
        state: &Mutex<AppState>,
        name: String,
        bytes: Vec<u8>,
        progress: UploadProgress,
    ) -> AppResult<Asset> {
        message::upload(state, name, bytes, progress).await
    }

    async fn start_gateway(&self, app: AppHandle, state: &Mutex<AppState>) -> AppResult<()> {
        gateway::start_gateway(app, state)
    }

    async fn golive_allowed(&self, state: &Mutex<AppState>) -> AppResult<bool> {
        voice::golive_allowed(state)
    }

    async fn prepare_voice_join(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
    ) -> AppResult<PreparedVoice> {
        voice::prepare_voice_join(state, channel_id).await
    }

    fn capture_account_guard(&self, state: &Mutex<AppState>) -> AppResult<AccountGuard> {
        voice::capture_account_guard(state)
    }

    #[cfg(windows)]
    async fn prepare_share(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
    ) -> AppResult<PreparedShare> {
        voice::prepare_share(state, channel_id).await
    }

    #[cfg(windows)]
    async fn prepare_watch(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
    ) -> AppResult<PreparedWatch> {
        voice::prepare_watch(state, channel_id).await
    }

    async fn guild_mute(
        &self,
        state: &Mutex<AppState>,
        guild_id: &str,
        user_id: &str,
        kind: MuteKind,
        on: bool,
    ) -> AppResult<()> {
        voice::guild_mute(state, guild_id, user_id, kind, on).await
    }

    async fn guild_mutes(&self, state: &Mutex<AppState>, guild_id: &str) -> AppResult<GuildMutes> {
        voice::guild_mutes(state, guild_id).await
    }

    async fn voice_kick(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        user_id: &str,
        guild_id: Option<&str>,
    ) -> AppResult<()> {
        voice::voice_kick(state, channel_id, user_id, guild_id).await
    }

    async fn voice_move(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        user_id: &str,
        from_channel_id: Option<&str>,
        guild_id: Option<&str>,
    ) -> AppResult<()> {
        voice::voice_move(state, channel_id, user_id, from_channel_id, guild_id).await
    }

    async fn guild_kick(
        &self,
        _state: &Mutex<AppState>,
        _guild_id: &str,
        _user_id: &str,
    ) -> AppResult<()> {
        Err(AppError::Other("OOPZ 暂不支持踢出服务器".into()))
    }

    async fn guild_ban(
        &self,
        _state: &Mutex<AppState>,
        _guild_id: &str,
        _user_id: &str,
    ) -> AppResult<()> {
        Err(AppError::Other("OOPZ 暂不支持封禁成员".into()))
    }

    fn system_sound_file(&self, name: &str) -> Option<PathBuf> {
        crate::audio::effect::system_file(name)
    }

    async fn item_sound_file(&self, _item: u64) -> AppResult<Option<PathBuf>> {
        Ok(None)
    }
}
