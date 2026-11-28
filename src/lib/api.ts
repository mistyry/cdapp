import { invoke as rawInvoke, type Channel, type InvokeArgs, type InvokeOptions } from "@tauri-apps/api/core";
import type { GuildAccess, Overwrite, UserOverwrite } from "./perms";

export type Raw = Record<string, any>;
export type Platform = "kook" | "oopz";
export type QrStatus =
  | { status: "waiting" | "scanned" | "unknown" }
  | { status: "confirmed"; me?: Raw };

export type Restore = { status: "none" } | { status: "ready"; me: Raw } | { status: "expired"; message: string };
export type OopzProfile = { uid: string; pid: string; name: string; avatar: string };
export type OopzRestore = { status: "none" } | { status: "ready"; me: OopzProfile } | { status: "expired"; message: string };

let onUnauthorized: (message: string, gen: number) => void = () => {};
let generation: () => number = () => 0;
export const setUnauthorizedHandler = (f: (message: string, gen: number) => void, gen: () => number) => {
  onUnauthorized = f;
  generation = gen;
};

let onOopzUnauthorized: (message: string, gen: number) => void = () => {};
let oopzGeneration: () => number = () => 0;
export const setOopzUnauthorizedHandler = (f: (message: string, gen: number) => void, gen: () => number) => {
  onOopzUnauthorized = f;
  oopzGeneration = gen;
};

async function invoke<T>(cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  const gen = generation();
  try {
    return await rawInvoke<T>(cmd, args, options);
  } catch (e) {
    if (errorKind(e) === "unauthorized") onUnauthorized(errorText(e), gen);
    throw e;
  }
}

function withOptional(base: Record<string, unknown>, extra?: Record<string, unknown>): InvokeArgs {
  if (!extra) return base;
  const out: Record<string, unknown> = { ...base };
  let changed = false;
  for (const [k, v] of Object.entries(extra)) {
    if (v !== undefined) {
      out[k] = v;
      changed = true;
    }
  }
  return changed ? out : base;
}

async function invokePlatform<T>(platform: Platform | undefined, cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  if (!platform || platform === "kook") {
    const payload = platform ? { ...args, platform } : args;
    return invoke<T>(cmd, payload, options);
  }
  const gen = oopzGeneration();
  try {
    return await rawInvoke<T>(cmd, { ...args, platform }, options);
  } catch (e) {
    if (errorKind(e) === "unauthorized") onOopzUnauthorized(errorText(e), gen);
    throw e;
  }
}

export type ThemeMode = "light" | "dark" | "system";
export type ThemeSnapshot = { mode: ThemeMode; revision: number };

export type ActivityKind = "game" | "application" | "music" | "talk_room";
export type MemberActivity = { kind: ActivityKind; name: string; detail?: string };
export type ActivityPrefs = { enabled: boolean; detectGame: boolean; detectMusic: boolean };
export type ActivityStatus = {
  detectedGame: string | null;
  detectedMusic: string | null;
  kookPublished: string | null;
  oopzPublished: string | null;
};
export type RunningAppCandidate = {
  processName: string;
  exeName: string;
  suggestedName: string;
  windowTitle: string;
};
export type CustomActivityItem = {
  processName: string;
  displayName: string;
  hidden: boolean;
  updatedAt: number;
  running: boolean;
  active: boolean;
  kookId: number | null;
  local: boolean;
};

export type InputDevice = { id: string; name: string; default: boolean };
export type AudioPrefs = { input: string | null; output: string | null; gain: number; master: number; effectVolume: number; effectsOff: number[]; muted: boolean; deafened: boolean; denoise?: boolean; denoiseMode?: DenoiseMode; pushToTalk?: boolean };
export type DenoiseMode = "agora" | "rnnoise";

export type ChannelDto = {
  id: string; name: string; kind: "category" | "text" | "voice" | "article" | "radio" | "unknown"; rawType: number;
  parentId: string | null; level: number; limit: number;
  overwrites?: Overwrite[]; userOverwrites?: UserOverwrite[];
  hasPassword?: boolean; permissionSync?: boolean;
  users?: VoiceUserDto[]; preview?: string;
  secret?: boolean; home?: boolean; temp?: boolean; rawKind?: string;
};
export type VoiceUserDto = {
  id: string; username: string; nickname: string; identifyNum: string; avatar: string;
  live: LiveInfo | null; pid?: string; commonId?: string;
};
export type LiveInfo = { resolution: number; frameRate: number; startTime: number; audienceCount: number; audienceLimit: number };

export type MemberDto = {
  id: string; username: string; nickname: string; identifyNum: string; avatar: string;
  online: boolean; mobileOnline?: boolean; bot: boolean; roles: number[]; color: number; pid?: string; commonId?: string;
  activity?: MemberActivity | null;
  hoistRoleId?: number; hoistRoleName?: string;
};
export type MemberPageDto = {
  items: MemberDto[]; page: number; pageTotal: number; total: number; online: number; offline: number;
  groupCounts?: Record<string, number>;
};

export type UserProfileActivityDto = {
  kind: ActivityKind;
  name: string;
  detail?: string;
  icon?: string;
  elapsed?: string;
  startedAt?: number;
};

export type UserProfileRoleDto = {
  id: number;
  name: string;
  color?: number;
  position: number;
};

export type UserProfileGuildDto = {
  guildId: string;
  inGuild?: boolean;
  isOwner?: boolean;
  roles?: UserProfileRoleDto[];
  roleIds?: number[];
  joinedAt?: number;
};

export type UserProfileDto = {
  id: string;
  platform: Platform;
  username: string;
  nickname?: string;
  identifyNum?: string;
  publicId?: string;
  avatar?: string;
  banner?: string;
  online: boolean;
  mobileOnline?: boolean;
  bot?: boolean;
  system?: boolean;
  deleted?: boolean;
  bio?: string;
  region?: string;
  joinedPlatformText?: string;
  activity?: UserProfileActivityDto | null;
  guild?: UserProfileGuildDto | null;
};

export type HistoryPage = { items: Raw[]; end: boolean };

export type UnreadDto = { guildId: string; channelId: string; unread: boolean; mentions: number; readAt: number };

export type MessageLocation = { id: string; channelId: string; createAt: number };

export type DmUserDto = { id: string; username: string; nickname: string; identifyNum: string; avatar: string; online: boolean; mobileOnline?: boolean; bot: boolean; system: boolean };
export type DmChatDto = { code: string; target: DmUserDto; preview: string; latestAt: number; readAt: number; unread: number; platform?: Platform };
export type DmPageDto = { items: DmChatDto[]; page: number; pageTotal: number; total: number };

export type DmSentDto = { id: string; code: string; createAt: number; rawTimestamp?: string };

export type EmojiItemDto = { id: string; name: string; animated: boolean };
export type EmojiSetDto = { guilds: Array<{ guildId: string; name: string; icon: string; items: EmojiItemDto[] }>; personal: EmojiItemDto[]; personalFailed: boolean; joined: string[] | null };

export const MsgType = { TEXT: 1, IMAGE: 2, FILE: 4, KMARKDOWN: 9 } as const;

export type AssetDto = {
  url: string; width?: number; height?: number; fileKey?: string; fileSize?: number;
  hash?: string; displayName?: string; animated?: boolean; attachmentType?: string;
};
export type MessageCtx = {
  platform?: Platform; guildId?: string; channelId?: string;
  rawTimestamp?: string; anchorId?: string; targetId?: string;
};
export type ShareTelemetry = {
  pushing: boolean; watching: boolean; voiceActive: boolean; voiceUid: number;
  voiceRttMs: number; voiceTxKbps: number; voiceRxKbps: number;
  voiceTxLoss: number; voiceRxLoss: number; voicePcmInFrames: number; voicePcmOutFrames: number;
  pushKbps: number; pushFps: number; watchKbps: number;
};
export type UploadProgress = { id: string; sent: number; total: number };
export const UPLOAD_LIMIT = 5 * 1024 * 1024;

export interface Saying { game: string; role_name: string; words: string }

export type StorageInfo = {
  status: "ready" | "missing" | "unwritable" | "locked";
  message?: string;
  root: string;
  defaultRoot: string;
  custom: boolean;
};

export type ShareSdk = { status: "ready"; version: string } | { status: "unavailable"; message: string };
export type ShareSource = {
  kind: "screen" | "window"; id: string; pid: number; primary: boolean;
  width: number; height: number; name: string; application: string;
};
export type ShareEvent =
  | { kind: "live"; width: number; height: number; watchable: boolean }
  | { kind: "tier"; resolution: number; frameRate: number; width: number; height: number }
  | { kind: "stats"; kbps: number; fps: number; width: number; height: number }
  | { kind: "ended"; message: string | null };
export type ShareStart = {
  channelId: string; sourceKind: "screen" | "window"; sourceId: string; sourcePid: number;
  resolution: number; frameRate: number; audio: boolean;
};
export type WatchEvent =
  | { kind: "waiting" }
  | { kind: "playing" }
  | { kind: "stats"; kbps: number; width: number; height: number; stalls: number }
  | { kind: "paused"; paused: boolean }
  | { kind: "ended"; message: string | null };

export type HotkeyEntry = { action: string; keys: string } & (
  | { status: "registered" | "invalid" | "suspended" }
  | { status: "duplicate"; with: string }
  | { status: "failed"; message: string }
);

export type GuildFolderInput = { id: string; name: string; color: number | null; guildIds: string[] };

export const api = {
  themePreferences: () => invoke<ThemeSnapshot>("theme_preferences"),
  setThemeMode: (mode: ThemeMode) => invoke<ThemeSnapshot>("set_theme_mode", { mode }),
  activityPrefs: () => invoke<ActivityPrefs>("activity_prefs"),
  setActivityPrefs: (prefs: ActivityPrefs) => invoke<ActivityPrefs>("set_activity_prefs", { prefs }),
  activityStatus: () => invoke<ActivityStatus>("activity_status"),
  activityRunningProcesses: () => invoke<RunningAppCandidate[]>("activity_running_processes"),
  activityCustomGames: () => invoke<CustomActivityItem[]>("activity_custom_games"),
  activitySaveCustomGame: (processName: string, displayName: string, preserveHidden?: boolean) =>
    invoke<CustomActivityItem[]>(
      "activity_save_custom_game",
      withOptional({ processName, displayName }, { preserveHidden }),
    ),
  activitySetCustomGameHidden: (processName: string, hidden: boolean) =>
    invoke<CustomActivityItem[]>("activity_set_custom_game_hidden", { processName, hidden }),
  activityDeleteCustomGame: (processName: string) =>
    invoke<CustomActivityItem[]>("activity_delete_custom_game", { processName }),
  storageInfo: () => invoke<StorageInfo>("storage_info"),
  storageRelocate: (path: string) => invoke<void>("storage_relocate", { path }),
  storageSwitch: (path: string | null) => invoke<void>("storage_switch", { path }),
  accountState: (user: string) => invoke<Record<string, unknown>>("account_state", { user }),
  setAccountState: (user: string, key: string, value: unknown) => invoke<void>("set_account_state", { user, key, value }),
  railOrder: (scope: string) => rawInvoke<string[]>("rail_order", { scope }),
  setRailOrder: (scope: string, order: string[]) => rawInvoke<void>("set_rail_order", { scope, order }),
  restart: () => invoke<void>("restart"),
  restoreSession: () => invoke<Restore>("restore_session"),
  oopzRestoreSession: () => rawInvoke<OopzRestore>("oopz_restore_session"),
  oopzSendSms: (phone: string, countryCode: string) => rawInvoke<void>("oopz_send_sms", { phone, countryCode }),
  oopzLoginSms: (phone: string, countryCode: string, code: string) => rawInvoke<OopzProfile>("oopz_login_sms", { phone, countryCode, code }),
  oopzLoginPassword: (phone: string, countryCode: string, password: string) => rawInvoke<OopzProfile>("oopz_login_password", { phone, countryCode, password }),
  oopzLogout: () => rawInvoke<void>("oopz_logout"),
  setActivePlatform: (platform: Platform) => rawInvoke<void>("set_active_platform", { platform }),
  sayings: () => invoke<Saying[]>("sayings"),
  soundSync: (progress: Channel<{ done: number; total: number }>) =>
    invoke<{ total: number; downloaded: number; failed: number }>("sound_sync", { progress }),
  denoiseSync: () => invoke<void>("denoise_sync"),
  shareSdkSync: (platform?: Platform) => invokePlatform<ShareSdk>(platform, "share_sdk_sync"),
  shareTelemetry: () => invoke<ShareTelemetry>("share_telemetry"),
  sharePreviewOpen: () => invoke<void>("share_preview_open"),
  sharePreviewClose: () => invoke<void>("share_preview_close"),
  shareSources: () => invoke<ShareSource[]>("share_sources"),
  shareThumbnail: (kind: ShareSource["kind"], id: string) => invoke<string | null>("share_thumbnail", { kind, id }),
  shareStart: (params: ShareStart, platform?: Platform) => invokePlatform<number>(platform, "share_start", { params }),
  shareStop: () => invoke<void>("share_stop"),
  shareUpdate: (generation: number, resolution: number, frameRate: number) =>
    invoke<void>("share_update", { generation, resolution, frameRate }),
  watchStart: (channelId: string, liver: string, volume: number, frames: Channel<ArrayBuffer>, platform?: Platform) =>
    invokePlatform<number>(platform, "watch_start", { channelId, liver, volume, frames }),
  watchStop: () => invoke<void>("watch_stop"),
  watchKeyFrame: (generation: number) => invoke<void>("watch_key_frame", { generation }),
  watchVolume: (generation: number, percent: number) => invoke<void>("watch_volume", { generation, percent }),
  watchRedirect: (generation: number, frames: Channel<ArrayBuffer>) =>
    invoke<void>("watch_redirect", { generation, frames }),
  watchPipOpen: (generation: number, seq: number) => invoke<void>("watch_pip_open", { generation, seq }),
  watchPipRatio: (width: number, height: number) => invoke<void>("watch_pip_ratio", { width, height }),
  watchPipClose: () => invoke<void>("watch_pip_close"),
  watchPipCurrent: () => invoke<{ generation: number; seq: number } | null>("watch_pip_current"),
  loginQrCode: () => invoke<string>("login_qr_code"),
  loginQrPoll: (content: string) => invoke<QrStatus>("login_qr_poll", { content }),
  loginQrCancel: (content: string) => invoke<void>("login_qr_cancel", { content }),
  logout: () => invoke<void>("logout"),
  me: (platform?: Platform) => invokePlatform<Raw>(platform, "me"),
  guilds: (platform?: Platform) => invokePlatform<Raw[]>(platform, "guilds"),
  guildFolders: (platform?: Platform) => invokePlatform<unknown>(platform, "guild_folders"),
  sortGuilds: (folders: GuildFolderInput[], platform?: Platform) =>
    invokePlatform<GuildFolderInput[]>(platform, "sort_guilds", { folders }),
  updateGuildFolder: (folderId: string, name: string, color: number | null, folders: GuildFolderInput[], platform?: Platform) =>
    invokePlatform<GuildFolderInput[]>(platform, "update_guild_folder", { folderId, name, color, folders }),
  channels: (guildId: string, platform?: Platform) => invokePlatform<ChannelDto[]>(platform, "channels", { guildId }),
  activateGuild: (guildId: string, platform?: Platform) => invokePlatform<Raw>(platform, "activate_guild", { guildId }),
  guildAccess: (guildId: string, platform?: Platform) => invokePlatform<GuildAccess>(platform, "guild_access", { guildId }),
  channelGuild: (channelId: string, platform?: Platform) => invokePlatform<string>(platform, "channel_guild", { channelId }),
  emojis: (platform?: Platform) => invokePlatform<EmojiSetDto>(platform, "emojis"),
  members: (guildId: string, channelId: string | undefined, page: number, platform?: Platform) =>
    invokePlatform<MemberPageDto>(platform, "members", { guildId, channelId, page }),
  userProfile: (userId: string, ctx?: { guildId?: string; platform?: Platform }) =>
    invokePlatform<UserProfileDto>(ctx?.platform, "user_profile", withOptional({ userId }, { guildId: ctx?.guildId })),
  subscribeMembers: (channelId: string, start: number, end: number, platform?: Platform) =>
    invokePlatform<void>(platform, "subscribe_members", { channelId, start, end }),
  messages: (channelId: string, before?: string, ctx?: { guildId?: string; platform?: Platform }) =>
    invokePlatform<HistoryPage>(ctx?.platform, "messages", withOptional({ channelId, before }, { guildId: ctx?.guildId })),
  messagesAfter: (channelId: string, after: string, ctx?: { guildId?: string; platform?: Platform }) =>
    invokePlatform<HistoryPage>(ctx?.platform, "messages_after", withOptional({ channelId, after }, { guildId: ctx?.guildId })),
  locateMessage: (msgId: string, platform?: Platform) => invokePlatform<MessageLocation | null>(platform, "locate_message", { msgId }),
  sendMessage: (channelId: string, kind: number, content: string, quote?: string, ctx?: { guildId?: string; platform?: Platform }) =>
    invokePlatform<Raw>(ctx?.platform, "send_message", withOptional({ channelId, kind, content, quote }, { guildId: ctx?.guildId })),
  updateMessage: (msgId: string, content: string, ctx?: Pick<MessageCtx, "guildId" | "channelId" | "rawTimestamp" | "platform">) =>
    invokePlatform<Raw>(ctx?.platform, "update_message", withOptional({ msgId, content }, {
      guildId: ctx?.guildId,
      channelId: ctx?.channelId,
      rawTimestamp: ctx?.rawTimestamp,
    })),
  deleteMessage: (msgId: string, ctx?: Pick<MessageCtx, "guildId" | "channelId" | "rawTimestamp" | "platform">) =>
    invokePlatform<Raw>(ctx?.platform, "delete_message", withOptional({ msgId }, {
      guildId: ctx?.guildId,
      channelId: ctx?.channelId,
      rawTimestamp: ctx?.rawTimestamp,
    })),
  reaction: (msgId: string, emoji: string, add: boolean, ctx?: Pick<MessageCtx, "guildId" | "channelId" | "anchorId" | "platform">) =>
    invokePlatform<Raw>(ctx?.platform, "reaction", withOptional({ msgId, emoji, add }, {
      guildId: ctx?.guildId,
      channelId: ctx?.channelId,
      anchorId: ctx?.anchorId,
    })),
  markRead: (channelId: string, msgId: string, time: number, ctx?: { guildId?: string; platform?: Platform }) =>
    invokePlatform<Raw>(ctx?.platform, "mark_read", withOptional({ channelId, msgId, time }, { guildId: ctx?.guildId })),
  unread: (guildIds?: string[], platform?: Platform) =>
    invokePlatform<UnreadDto[]>(platform, "unread", guildIds ? { guildIds } : undefined),
  conversations: (platform?: Platform) => invokePlatform<Raw>(platform, "conversations"),
  dmChats: (page: number, platform?: Platform) => invokePlatform<DmPageDto>(platform, "dm_chats", { page }),
  openDm: (userId: string, platform?: Platform) => invokePlatform<DmChatDto>(platform, "open_dm", { userId }),
  dmMessages: (chatCode: string, before?: string, platform?: Platform) =>
    invokePlatform<HistoryPage>(platform, "dm_messages", { chatCode, before }),
  markDmRead: (chatCode: string, msgId: string, time: number, platform?: Platform) =>
    invokePlatform<void>(platform, "mark_dm_read", { chatCode, msgId, time }),
  sendDirect: (userId: string, kind: number, content: string, quote?: string, ctx?: { chatCode?: string; platform?: Platform }) =>
    invokePlatform<DmSentDto>(ctx?.platform, "send_direct", withOptional({ userId, kind, content, quote }, { chatCode: ctx?.chatCode })),
  updateDmMessage: (msgId: string, content: string, ctx?: Pick<MessageCtx, "channelId" | "targetId" | "rawTimestamp" | "platform">) =>
    invokePlatform<void>(ctx?.platform, "update_dm_message", withOptional({ msgId, content }, {
      channelId: ctx?.channelId,
      targetId: ctx?.targetId,
      rawTimestamp: ctx?.rawTimestamp,
    })),
  deleteDmMessage: (msgId: string, ctx?: Pick<MessageCtx, "channelId" | "targetId" | "rawTimestamp" | "platform">) =>
    invokePlatform<void>(ctx?.platform, "delete_dm_message", withOptional({ msgId }, {
      channelId: ctx?.channelId,
      targetId: ctx?.targetId,
      rawTimestamp: ctx?.rawTimestamp,
    })),
  dmReaction: (msgId: string, emoji: string, add: boolean, ctx?: Pick<MessageCtx, "channelId" | "targetId" | "anchorId" | "platform">) =>
    invokePlatform<void>(ctx?.platform, "dm_reaction", withOptional({ msgId, emoji, add }, {
      channelId: ctx?.channelId,
      targetId: ctx?.targetId,
      anchorId: ctx?.anchorId,
    })),
  upload: (id: string, name: string, bytes: Uint8Array, platform?: Platform) => {
    const headers: Record<string, string> = { "x-upload-id": id, "x-file-name": encodeURIComponent(name) };
    if (platform) headers["x-platform"] = platform;
    if (platform === "oopz") {
      const gen = oopzGeneration();
      return rawInvoke<AssetDto>("upload", bytes, { headers }).catch((e) => {
        if (errorKind(e) === "unauthorized") onOopzUnauthorized(errorText(e), gen);
        throw e;
      });
    }
    return invoke<AssetDto>("upload", bytes, { headers });
  },
  uploadCancel: (id: string) => invoke<void>("upload_cancel", { id }),
  gatewayStart: (platform?: Platform) => invokePlatform<void>(platform, "gateway_start"),
  gatewayReconnect: (platform?: Platform) => invokePlatform<void>(platform, "gateway_reconnect"),
  gatewayStop: (platform?: Platform) => invokePlatform<void>(platform, "gateway_stop"),
  clientLog: (level: "info" | "warn" | "debug", message: string) => rawInvoke<void>("client_log", { level, message }),
  voiceJoin: (
    channelId: string,
    request: number,
    muted = false,
    deafened = false,
    micBeforeDeaf: boolean | null = null,
    password: string | null = null,
    ctx?: { platform?: Platform; guildId?: string },
  ) =>
    invokePlatform<number>(ctx?.platform, "voice_join", withOptional(
      { channelId, request, audio: { muted, deafened, micBeforeDeaf }, password },
      { guildId: ctx?.guildId },
    )),
  voiceLeave: (requestOrPlatform?: number | Platform, platform?: Platform) => {
    const request = typeof requestOrPlatform === "number" ? requestOrPlatform : undefined;
    const p = typeof requestOrPlatform === "string" ? requestOrPlatform : platform;
    return invokePlatform<void>(p, "voice_leave", request !== undefined ? { request } : undefined);
  },
  voiceWake: () => invoke<void>("voice_wake"),
  goliveAllowed: (platform?: Platform) => invokePlatform<boolean>(platform, "golive_allowed"),
  voiceSetMic: (generation: number, paused: boolean) => invoke<void>("voice_set_mic", { generation, paused }),
  audioInputs: () => invoke<{ devices: InputDevice[]; selected: string | null }>("audio_inputs"),
  setAudioInput: (id: string | null) => invoke<void>("set_audio_input", { id }),
  voiceSetDeafen: (generation: number, deafened: boolean) => invoke<void>("voice_set_deafen", { generation, deafened }),
  audioOutputs: () => invoke<{ devices: InputDevice[]; selected: string | null }>("audio_outputs"),
  setAudioOutput: (id: string | null) => invoke<void>("set_audio_output", { id }),
  voiceSetVolume: (userId: string, percent: number) => invoke<void>("voice_set_volume", { userId, percent }),
  guildMute: (guildId: string, userId: string, kind: "mute" | "deafen", on: boolean, platform?: Platform) =>
    invokePlatform<void>(platform, "guild_mute", { guildId, userId, kind, on }),
  guildMutes: (guildId: string, platform?: Platform) =>
    invokePlatform<{ mute: string[]; deafen: string[] }>(platform, "guild_mutes", { guildId }),
  voiceKick: (channelId: string, userId: string, ctx?: { guildId?: string; platform?: Platform }) =>
    invokePlatform<void>(ctx?.platform, "voice_kick", withOptional({ channelId, userId }, { guildId: ctx?.guildId })),
  voiceMove: (channelId: string, userId: string, ctx?: { fromChannelId?: string; guildId?: string; platform?: Platform }) =>
    invokePlatform<void>(ctx?.platform, "voice_move", withOptional({ channelId, userId }, {
      fromChannelId: ctx?.fromChannelId,
      guildId: ctx?.guildId,
    })),
  guildKick: (guildId: string, userId: string, platform?: Platform) =>
    invokePlatform<void>(platform, "guild_kick", { guildId, userId }),
  guildBan: (guildId: string, userId: string, platform?: Platform) =>
    invokePlatform<void>(platform, "guild_ban", { guildId, userId }),
  voiceSetPeerDenoise: (userId: string, on: boolean) => invoke<void>("voice_set_peer_denoise", { userId, on }),
  voiceSetMaster: (percent: number) => invoke<void>("voice_set_master", { percent }),
  voiceSetGain: (percent: number) => invoke<number>("voice_set_gain", { percent }),
  micTest: (on: boolean, request?: number) => invoke<void>("mic_test", { on, request }),
  voiceSetDenoise: (on: boolean, mode?: DenoiseMode) => invoke<void>("voice_set_denoise", { on, mode: mode ?? null }),
  audioPrefs: () => invoke<AudioPrefs>("audio_prefs"),
  setVoiceSwitches: (muted: boolean, deafened: boolean) => invoke<void>("set_voice_switches", { muted, deafened }),
  voiceSetInputMode: (pushToTalk: boolean) => invoke<void>("voice_set_input_mode", { pushToTalk }),
  voiceSetTalk: (open: boolean) => invoke<boolean>("voice_set_talk", { open }),
  hotkeyList: () => invoke<HotkeyEntry[]>("hotkey_list"),
  hotkeyBind: (action: string, keys: string | null) => invoke<HotkeyEntry[]>("hotkey_bind", { action, keys }),
  hotkeyReload: () => invoke<HotkeyEntry[]>("hotkey_reload"),
  hotkeySuspend: (on: boolean, token: number) => invoke<HotkeyEntry[]>("hotkey_suspend", { on, token }),
  hotkeyHeld: (action: string) => invoke<boolean>("hotkey_held", { action }),
  effectPlay: (id: number, preview = false) => invoke<void>("effect_play", { id, preview }),
  effectPlayItem: (item: number) => invoke<void>("effect_play_item", { item }),
  setEffectVolume: (percent: number) => invoke<void>("set_effect_volume", { percent }),
  setEffectEnabled: (id: number, on: boolean) => invoke<void>("set_effect_enabled", { id, on }),
};

export type ErrorKind = "not_sent" | "rejected" | "uncertain" | "local" | "unauthorized" | "rate_limited";
const KINDS: ErrorKind[] = ["not_sent", "rejected", "uncertain", "local", "unauthorized", "rate_limited"];

function appError(e: unknown): { kind: ErrorKind; message: string } | null {
  let value = e;
  if (typeof value === "string") {
    try {
      value = JSON.parse(value);
    } catch {
      return null;
    }
  }
  if (!value || typeof value !== "object") return null;
  const { kind, message } = value as Raw;
  return KINDS.includes(kind) && typeof message === "string" ? { kind, message } : null;
}

export function errorText(e: unknown): string {
  const app = appError(e);
  if (app) return app.message;
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  if (e && typeof e === "object" && typeof (e as Raw).message === "string") return (e as Raw).message;
  return "未知错误";
}

export function errorKind(e: unknown): ErrorKind {
  return appError(e)?.kind ?? "uncertain";
}
