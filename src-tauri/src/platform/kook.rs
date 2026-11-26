mod folders;

use std::path::PathBuf;
#[cfg(windows)]
use std::sync::Arc;
use std::sync::Mutex;

use serde_json::Value;
use tauri::AppHandle;

use super::{
    AccountGuard, AccountGuardCheck, Asset, Channel, ChannelUnread, DmChat, DmPage, DmSent,
    EmojiSet, GatewayEvent, GuildAccess, GuildFolderEntry, GuildMutes, History, MemberPage,
    MessageContext, MessageLocation, MuteKind, Platform, PlatformBackend, PreparedVoice, ReadyKind,
    UploadProgress, VoiceStarter,
};
#[cfg(windows)]
use super::{PreparedShare, PreparedWatch};
use crate::audio::denoise::Mode;
use crate::commands::{
    AppState, GatewayStatus, api_from, check, check_loaded, emit_session_expired, expire, lock,
    note, stop_voice_for, token_of, wake_voice, with_api_mutex,
};
use crate::error::{AppError, AppResult};
use crate::kook::api::Api;
use crate::kook::gate::Need;
use crate::kook::model::id_str;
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
            use tauri::Manager;
            if expire(&app.state::<Mutex<AppState>>(), &token) {
                stop_voice_for(&app, Some(Platform::Kook));
                let _ = emit_session_expired(&app, Platform::Kook, message);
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
    async fn me(&self, state: &Mutex<AppState>) -> AppResult<Value> {
        let token = token_of(state)?;
        let me = with_api_mutex(state, move |a| async move { a.me().await }).await?;
        let id = id_str(me.get("id"));
        note(state, &token, |g| g.me = id);
        Ok(me)
    }

    async fn guilds(&self, state: &Mutex<AppState>) -> AppResult<Value> {
        let token = token_of(state)?;
        let list = with_api_mutex(state, move |a| async move { a.guilds().await }).await?;
        if let Some(items) = list.as_array() {
            let ids = items.iter().filter_map(|g| id_str(g.get("id"))).collect();
            note(state, &token, |g| g.retain_guilds(&ids));
        }
        Ok(list)
    }

    async fn guild_folders(&self, state: &Mutex<AppState>) -> AppResult<Value> {
        with_api_mutex(state, move |a| async move { a.guild_folders().await }).await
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
        color: Option<u32>,
        folders: Vec<GuildFolderEntry>,
    ) -> AppResult<Vec<GuildFolderEntry>> {
        folders::update_guild_folder(state, folder_id, name, color, folders).await
    }

    async fn channels(&self, state: &Mutex<AppState>, guild_id: &str) -> AppResult<Vec<Channel>> {
        let token = token_of(state)?;
        let ticket = lock(state)?.gate.ticket();
        let gid = guild_id.to_owned();
        let list = with_api_mutex(state, move |a| async move { a.channels(&gid).await }).await?;
        note(state, &token, |g| g.set_channels(guild_id, &list, ticket));
        Ok(list)
    }

    async fn channel_guild(&self, state: &Mutex<AppState>, channel_id: &str) -> AppResult<String> {
        let cid = channel_id.to_owned();
        with_api_mutex(state, move |a| async move { a.channel_guild(&cid).await }).await
    }

    async fn guild_access(
        &self,
        state: &Mutex<AppState>,
        guild_id: &str,
    ) -> AppResult<GuildAccess> {
        let token = token_of(state)?;
        let ticket = lock(state)?.gate.ticket();
        let gid = guild_id.to_owned();
        let access =
            with_api_mutex(state, move |a| async move { a.guild_access(&gid).await }).await?;
        let copy = access.clone();
        note(state, &token, |g| g.set_access(guild_id, copy, ticket));
        Ok(access)
    }

    async fn members(
        &self,
        state: &Mutex<AppState>,
        guild_id: &str,
        channel_id: Option<&str>,
        page: u32,
    ) -> AppResult<MemberPage> {
        let gid = guild_id.to_owned();
        let cid = channel_id.map(str::to_owned);
        with_api_mutex(state, move |a| async move {
            a.members(&gid, cid.as_deref(), page).await
        })
        .await
    }

    async fn subscribe_members(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        start: i64,
        end: i64,
    ) -> AppResult<()> {
        let session = lock(state)?.session_id.clone();
        let session = session.ok_or_else(|| AppError::Other("网关未就绪".into()))?;
        let cid = channel_id.to_owned();
        with_api_mutex(state, move |a| async move {
            a.subscribe_members(&cid, start, end, &session).await
        })
        .await
        .map(|_| ())
    }

    async fn activate_guild(&self, state: &Mutex<AppState>, guild_id: &str) -> AppResult<Value> {
        let session = lock(state)?.session_id.clone();
        let session = session.ok_or_else(|| AppError::Other("网关未就绪".into()))?;
        let gid = guild_id.to_owned();
        with_api_mutex(state, move |a| async move {
            a.activate_guild(&gid, &session).await
        })
        .await
    }

    async fn emojis(&self, state: &Mutex<AppState>) -> AppResult<EmojiSet> {
        with_api_mutex(state, move |a| async move { a.emojis().await }).await
    }

    async fn messages(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        before: Option<&str>,
        _guild_id: Option<&str>,
    ) -> AppResult<History> {
        check(state, channel_id, Need::Read)?;
        let cid = channel_id.to_owned();
        let before = before.map(str::to_owned);
        with_api_mutex(state, move |a| async move {
            a.messages(&cid, before.as_deref()).await
        })
        .await
    }

    async fn messages_after(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        after: &str,
        _guild_id: Option<&str>,
    ) -> AppResult<History> {
        check(state, channel_id, Need::Read)?;
        let cid = channel_id.to_owned();
        let after = after.to_owned();
        with_api_mutex(state, move |a| async move {
            a.messages_after(&cid, &after).await
        })
        .await
    }

    async fn locate_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
    ) -> AppResult<Option<MessageLocation>> {
        let id = msg_id.to_owned();
        with_api_mutex(state, move |a| async move { a.locate_message(&id).await }).await
    }

    async fn send_message(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        kind: u8,
        content: &str,
        quote: Option<&str>,
        _guild_id: Option<&str>,
    ) -> AppResult<Value> {
        check(state, channel_id, Need::Send)?;
        let cid = channel_id.to_owned();
        let content = content.to_owned();
        let quote = quote.map(str::to_owned);
        with_api_mutex(state, move |a| async move {
            a.send_message(&cid, kind, &content, quote.as_deref()).await
        })
        .await
    }

    async fn update_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        content: &str,
        _ctx: &MessageContext,
    ) -> AppResult<()> {
        let msg_id = msg_id.to_owned();
        let content = content.to_owned();
        with_api_mutex(state, move |a| async move {
            a.update_message(&msg_id, &content).await
        })
        .await
    }

    async fn delete_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        _ctx: &MessageContext,
    ) -> AppResult<()> {
        let msg_id = msg_id.to_owned();
        with_api_mutex(
            state,
            move |a| async move { a.delete_message(&msg_id).await },
        )
        .await
    }

    async fn reaction(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        emoji: &str,
        add: bool,
        _ctx: &MessageContext,
    ) -> AppResult<()> {
        let msg_id = msg_id.to_owned();
        let emoji = emoji.to_owned();
        with_api_mutex(state, move |a| async move {
            a.reaction(&msg_id, &emoji, add).await
        })
        .await
    }

    async fn mark_read(
        &self,
        state: &Mutex<AppState>,
        channel_id: &str,
        msg_id: &str,
        time: i64,
        _guild_id: Option<&str>,
    ) -> AppResult<Value> {
        let cid = channel_id.to_owned();
        let msg_id = msg_id.to_owned();
        with_api_mutex(state, move |a| async move {
            a.mark_read(&cid, &msg_id, time).await
        })
        .await
    }

    async fn unread(
        &self,
        state: &Mutex<AppState>,
        _guild_ids: Option<&[String]>,
    ) -> AppResult<Vec<ChannelUnread>> {
        with_api_mutex(state, move |a| async move { a.unread().await }).await
    }

    async fn conversations(&self, state: &Mutex<AppState>) -> AppResult<Value> {
        with_api_mutex(state, move |a| async move { a.conversations().await }).await
    }

    async fn dm_chats(&self, state: &Mutex<AppState>, page: u32) -> AppResult<DmPage> {
        with_api_mutex(state, move |a| async move { a.dm_chats(page).await }).await
    }

    async fn open_dm(&self, state: &Mutex<AppState>, user_id: &str) -> AppResult<DmChat> {
        let uid = user_id.to_owned();
        with_api_mutex(state, move |a| async move { a.open_dm(&uid).await }).await
    }

    async fn dm_messages(
        &self,
        state: &Mutex<AppState>,
        chat_code: &str,
        before: Option<&str>,
    ) -> AppResult<History> {
        let code = chat_code.to_owned();
        let before = before.map(str::to_owned);
        with_api_mutex(state, move |a| async move {
            a.dm_messages(&code, before.as_deref()).await
        })
        .await
    }

    async fn mark_dm_read(
        &self,
        state: &Mutex<AppState>,
        chat_code: &str,
        msg_id: &str,
        time: i64,
    ) -> AppResult<()> {
        let code = chat_code.to_owned();
        let msg_id = msg_id.to_owned();
        with_api_mutex(state, move |a| async move {
            a.mark_dm_read(&code, &msg_id, time).await
        })
        .await
    }

    async fn send_direct(
        &self,
        state: &Mutex<AppState>,
        user_id: &str,
        kind: u8,
        content: &str,
        quote: Option<&str>,
        _chat_code: Option<&str>,
    ) -> AppResult<DmSent> {
        let uid = user_id.to_owned();
        let content = content.to_owned();
        let quote = quote.map(str::to_owned);
        with_api_mutex(state, move |a| async move {
            a.send_direct(&uid, kind, &content, quote.as_deref()).await
        })
        .await
    }

    async fn update_dm_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        content: &str,
        _ctx: &MessageContext,
    ) -> AppResult<()> {
        let msg_id = msg_id.to_owned();
        let content = content.to_owned();
        with_api_mutex(state, move |a| async move {
            a.update_dm_message(&msg_id, &content).await
        })
        .await
    }

    async fn delete_dm_message(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        _ctx: &MessageContext,
    ) -> AppResult<()> {
        let msg_id = msg_id.to_owned();
        with_api_mutex(
            state,
            move |a| async move { a.delete_dm_message(&msg_id).await },
        )
        .await
    }

    async fn dm_reaction(
        &self,
        state: &Mutex<AppState>,
        msg_id: &str,
        emoji: &str,
        add: bool,
        _ctx: &MessageContext,
    ) -> AppResult<()> {
        let msg_id = msg_id.to_owned();
        let emoji = emoji.to_owned();
        with_api_mutex(state, move |a| async move {
            a.dm_reaction(&msg_id, &emoji, add).await
        })
        .await
    }

    async fn upload(
        &self,
        state: &Mutex<AppState>,
        name: String,
        bytes: Vec<u8>,
        progress: UploadProgress,
    ) -> AppResult<Asset> {
        with_api_mutex(state, move |a| async move {
            a.upload(name, bytes, progress).await
        })
        .await
    }

    async fn start_gateway(&self, app: AppHandle, state: &Mutex<AppState>) -> AppResult<()> {
        use tauri::{Emitter, Manager};
        let api = api_from(state)?;
        let token = api.token().unwrap_or_default().to_owned();
        let (stop_tx, stop_rx) = tokio::sync::watch::channel(false);
        let wake = std::sync::Arc::new(tokio::sync::Notify::new());
        let generation = {
            let mut s = lock(state)?;
            if let Some(old) = s.gateway_stop.replace(stop_tx) {
                let _ = old.send(true);
            }
            s.gateway_wake = Some(wake.clone());
            s.session_id = None;
            s.gateway_gen += 1;
            s.gateway_gen
        };
        let fetch = move || {
            let api = api.clone();
            async move { api.gateway_url().await }
        };
        let current = {
            let app = app.clone();
            let token = token.clone();
            move || {
                app.state::<Mutex<AppState>>().lock().is_ok_and(|s| {
                    s.token.as_deref() == Some(token.as_str()) && s.gateway_gen == generation
                })
            }
        };
        let set_session = |app: &AppHandle, token: &str, generation: u64, id: Option<String>| {
            let state = app.state::<Mutex<AppState>>();
            let Ok(mut s) = state.lock() else {
                return false;
            };
            if token.is_empty() || s.token.as_deref() != Some(token) || s.gateway_gen != generation
            {
                return false;
            }
            s.session_id = id;
            true
        };
        let cfg = crate::kook::gateway::Config::default();
        tauri::async_runtime::spawn(crate::kook::gateway::run(
            fetch,
            cfg,
            stop_rx,
            wake,
            move |ev| {
                let r = match ev {
                    GatewayEvent::Ready { session_id, kind } => {
                        if !set_session(&app, &token, generation, Some(session_id)) {
                            return;
                        }
                        if kind != ReadyKind::New {
                            wake_voice(&app, Platform::Kook);
                        }
                        app.emit(
                            "gateway://status",
                            GatewayStatus::Ready {
                                platform: Platform::Kook,
                                kind,
                            },
                        )
                    }
                    GatewayEvent::Event(v) => {
                        if !current() {
                            return;
                        }
                        app.emit("gateway://event", v)
                    }
                    GatewayEvent::Disconnected { reason, retry_in } => {
                        if !set_session(&app, &token, generation, None) {
                            return;
                        }
                        let retry_in_ms = u64::try_from(retry_in.as_millis()).unwrap_or(u64::MAX);
                        app.emit(
                            "gateway://status",
                            GatewayStatus::Disconnected {
                                platform: Platform::Kook,
                                reason,
                                retry_in_ms,
                            },
                        )
                    }
                    GatewayEvent::Expired(message) => {
                        if !expire(&app.state::<Mutex<AppState>>(), &token) {
                            return;
                        }
                        stop_voice_for(&app, Some(Platform::Kook));
                        emit_session_expired(&app, Platform::Kook, message)
                    }
                };
                if let Err(e) = r {
                    log::warn!("事件广播失败：{e}");
                }
            },
        ));
        Ok(())
    }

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
            vendor: None,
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
        _guild_id: Option<&str>,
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
        _from_channel_id: Option<&str>,
        _guild_id: Option<&str>,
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
