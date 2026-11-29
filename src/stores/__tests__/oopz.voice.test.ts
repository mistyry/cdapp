import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  activeGatewayListeners,
  auto,
  calls,
  flush,
  gatewayListenCount,
  gatewayUnlistenCount,
  installSessionMocks,
  listenCalls,
  resetOopzSession,
  unlistenCalls,
} from "./helpers/sessionFixture";

installSessionMocks();

const {
  session, enter, loginKookComplete, setOopzSession, enterWorkspace, selectGuild, selectChannel,
  loadDms, loadDmHistory, liveOf, onEvent, onGatewayStatus, reconnectNow,
  openPlatformLogin, expire, expireOopz, logoutOopz, logout, enterVoice, guildOfAny,
  loadAccess, reloadChannels, readableIn, voiceBlockIn, groupById,
} = await import("../session");
const { ui } = await import("../ui");
const { Perm } = await import("../../lib/perms");
const { api } = await import("../../lib/api");
const { voice, voicePlatform, onVoiceEvent, micTest, startMicTest } = await import("../voice");
const { share, defaultTierFor, resolutionsFor, frameRatesFor, startShare } = await import("../share");
const { modPerms, moveToVoice, isMe } = await import("../moderation");

const KOOK_PERMS =
  Perm.VIEW | Perm.SEND | Perm.REACT | Perm.VOICE_CONNECT |
  Perm.VOICE_MANAGE | Perm.SERVER_MUTE | Perm.SERVER_DEAFEN | Perm.KICK | Perm.BAN;

beforeAll(() => installSessionMocks());
beforeEach(() => resetOopzSession(logout, KOOK_PERMS));

test("OOPZ 网关直播态、成员移动竞态跟进及跨平台语音解耦与能力收口", async () => {
  auto.me = () => ({ id: "k1", username: "kooker" });
  auto.voice_join = () => 11;
  auto.golive_allowed = () => true;
  auto.share_sdk_sync = () => ({ status: "ready", version: "4" });

  await enter({ id: "k1", username: "kooker" });
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await flush();
  await flush();
  await selectGuild("og1");

  onEvent({
    platform: "oopz",
    type: "SYS_MSG",
    content: {
      type: "live_status_changed",
      body: {
        user: { id: "ou2", live_info: { in_live: true, resolution: 720, frame_rate: 30, live_start_time: 0, audience_count: 1, audience_limit: 20 } },
        channel: { id: "ov1", guild_id: "og1" },
      },
    },
  });
  expect(liveOf("ov1", "ou2")).toMatchObject({ resolution: 720, frameRate: 30 });

  onEvent({
    platform: "oopz", channelType: "GROUP", type: "CHANNEL_MSG", msgId: "echo1", msgTimestamp: 999,
    toUserId: "ot1", fromUserId: "o1", content: { type: 1, content: "自身回显" },
    extra: { type: 1, guild_id: "og1", author: { id: "o1", username: "oopzer" } },
  });
  expect(session.unread.ot1).toBeUndefined();

  await selectGuild("kg1");
  await enterVoice("ov1");
  expect(voicePlatform()).toBe("oopz");
  expect(calls.some((c) => c.cmd === "share_sdk_sync" && c.args?.platform === "oopz")).toBe(true);
  expect(calls.some((c) => c.cmd === "golive_allowed" && c.args?.platform === "oopz")).toBe(true);
  expect(calls.some((c) => c.cmd === "voice_join" && c.args.channelId === "ov1" && c.args.guildId === "og1" && c.args.platform === "oopz")).toBe(true);

  expect(modPerms("ov1")).toEqual({ voiceManage: true, mute: true, deafen: false, kick: false, ban: false });
  expect(isMe("o1")).toBe(true);
  expect(isMe("k1")).toBe(false);

  await moveToVoice("ov2", "ou2");
  expect(calls.find((c) => c.cmd === "voice_move")?.args).toEqual({
    channelId: "ov2", userId: "ou2", fromChannelId: "ov1", guildId: "og1", platform: "oopz",
  });

  expect(defaultTierFor("oopz")).toEqual({ resolution: 360, frameRate: 15 });
  expect(resolutionsFor("oopz").map((r) => r.v)).toEqual([360, 720, 1080]);
  expect(frameRatesFor("oopz").map((f) => f.v)).toEqual([15, 30, 60]);

  auto.share_start = () => Promise.reject(JSON.stringify({ kind: "rejected", message: "当前权益不支持该清晰度或帧率" }));
  await startShare({ kind: "screen", id: "1", pid: 0, primary: true, width: 1920, height: 1080, name: "\\\\.\\DISPLAY1", application: "" }, 1080, 60, false);
  expect(share.error).toBe("当前权益不支持该清晰度或帧率");
  expect(session.error).toBe("当前权益不支持该清晰度或帧率");

  onVoiceEvent({ generation: 11, channelId: "ov1", event: { type: "state", phase: "connected" } });
  onVoiceEvent({ generation: 11, channelId: "ov1", event: { type: "state", phase: "disconnected", reason: "replaced" } });
  calls.length = 0;
  onEvent({ platform: "oopz", type: "SYS_MSG", content: { type: "move_to_channel", body: { id: "ov2", area: "og1", from: "ov1" } } });
  await flush();
  expect(calls.some((c) => c.cmd === "voice_join" && c.args.channelId === "ov2" && c.args.platform === "oopz")).toBe(true);
});

test("gateway://status 按 platform 隔离重连状态、补偿范围与语音唤醒", async () => {
  auto.me = () => ({ id: "k1", username: "kooker" });
  auto.voice_join = ({ channelId }) => (channelId === "kv1" ? 31 : 32);
  auto.dm_chats = ({ platform } = {}) =>
    platform === "oopz"
      ? { items: [{ code: "odm-1", target: { id: "ou9", username: "友9", nickname: "友9", identifyNum: "", avatar: "", online: true, bot: false, system: false }, preview: "o", latestAt: 20, readAt: 0, unread: 0 }], page: 1, pageTotal: 1, total: 1 }
      : { items: [{ code: "kdm-1", target: { id: "ku9", username: "k友", nickname: "k友", identifyNum: "", avatar: "", online: true, bot: false, system: false }, preview: "k", latestAt: 10, readAt: 0, unread: 0 }], page: 1, pageTotal: 1, total: 1 };

  await enter({ id: "k1", username: "kooker" });
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await flush();
  await flush();
  await loadDms();
  await selectGuild("kg1");
  await selectGuild("og1");
  await loadDmHistory("kdm-1");
  await loadDmHistory("odm-1");
  onGatewayStatus({ state: "ready", platform: "kook", kind: "new" });
  onGatewayStatus({ state: "ready", platform: "oopz", kind: "new" });
  for (let i = 0; i < 6; i++) await flush();

  await enterVoice("kv1");
  onVoiceEvent({ generation: 31, channelId: "kv1", event: { type: "state", phase: "connected" } });
  expect(voicePlatform()).toBe("kook");

  calls.length = 0;
  onGatewayStatus({ state: "disconnected", platform: "oopz", reason: "oopz drop", retry_in_ms: 5000 });
  expect(session.gateways.oopz.status).toBe("reconnecting");
  expect(session.gateways.kook.status).toBe("online");
  expect(session.gateway).toBe("reconnecting");
  expect(session.gatewayInfo?.reason).toBe("oopz drop");
  reconnectNow();
  expect(calls.filter((c) => c.cmd === "gateway_reconnect").map((c) => c.args?.platform)).toEqual(["oopz"]);

  onGatewayStatus({ state: "ready", platform: "kook", kind: "resumed" });
  expect(session.gateway).toBe("reconnecting");
  expect(session.gatewayInfo?.reason).toBe("oopz drop");

  calls.length = 0;
  onGatewayStatus({ state: "ready", platform: "oopz", kind: "rebuilt" });
  for (let i = 0; i < 6; i++) await flush();
  expect(calls.some((c) => c.cmd === "voice_wake")).toBe(false);
  expect(calls.some((c) => c.cmd === "activate_guild")).toBe(false);
  expect(calls.some((c) => c.cmd === "messages" && c.args.channelId === "kt1")).toBe(false);
  expect(calls.some((c) => c.cmd === "dm_messages" && c.args.chatCode === "kdm-1")).toBe(false);
  expect(calls.some((c) => c.cmd === "guild_access" && c.args.guildId === "kg1")).toBe(false);
  expect(calls.some((c) => c.cmd === "unread" && c.args?.platform !== "oopz")).toBe(false);
  expect(calls.some((c) => c.cmd === "dm_chats" && c.args?.platform !== "oopz")).toBe(false);
  expect(calls.some((c) => c.cmd === "messages" && c.args.channelId === "ot1")).toBe(true);
  expect(calls.some((c) => c.cmd === "dm_messages" && c.args.chatCode === "odm-1")).toBe(true);
  expect(calls.some((c) => c.cmd === "guild_access" && c.args.guildId === "og1")).toBe(true);
  expect(calls.some((c) => c.cmd === "unread" && c.args?.platform === "oopz")).toBe(true);
  expect(calls.some((c) => c.cmd === "dm_chats" && c.args?.platform === "oopz")).toBe(true);

  await enterVoice("ov1");
  onVoiceEvent({ generation: 32, channelId: "ov1", event: { type: "state", phase: "connected" } });
  expect(voicePlatform()).toBe("oopz");

  calls.length = 0;
  onGatewayStatus({ state: "ready", platform: "kook", kind: "rebuilt" });
  for (let i = 0; i < 6; i++) await flush();
  expect(calls.some((c) => c.cmd === "voice_wake")).toBe(false);
  expect(calls.some((c) => c.cmd === "activate_guild" && c.args.guildId === "kg1")).toBe(true);
  expect(calls.some((c) => c.cmd === "messages" && c.args.channelId === "kt1")).toBe(true);
  expect(calls.some((c) => c.cmd === "dm_messages" && c.args.chatCode === "kdm-1")).toBe(true);
  expect(calls.some((c) => c.cmd === "unread" && c.args?.platform === "kook")).toBe(true);
  expect(calls.some((c) => c.cmd === "dm_chats" && c.args?.platform === "kook")).toBe(true);
  expect(calls.some((c) => c.cmd === "messages" && c.args.channelId === "ot1")).toBe(false);
  expect(calls.some((c) => c.cmd === "dm_messages" && c.args.chatCode === "odm-1")).toBe(false);
  expect(calls.some((c) => c.cmd === "unread" && c.args?.platform === "oopz")).toBe(false);
  expect(calls.some((c) => c.cmd === "dm_chats" && c.args?.platform === "oopz")).toBe(false);

  calls.length = 0;
  onGatewayStatus({ state: "ready", platform: "oopz", kind: "rebuilt" });
  for (let i = 0; i < 6; i++) await flush();
  expect(calls.some((c) => c.cmd === "voice_wake")).toBe(true);
});

test("OOPZ 401 精确离开 OOPZ 语音且不误伤 KOOK 语音，login 阶段单端清理完整销毁监听与状态", async () => {
  auto.me = () => ({ id: "k1", username: "kooker" });
  auto.voice_join = ({ channelId }) => (channelId === "ov1" ? 51 : 52);

  await enter({ id: "k1", username: "kooker" });
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await flush();
  await flush();
  await selectGuild("og1");
  await enterVoice("ov1");
  onVoiceEvent({ generation: 51, channelId: "ov1", event: { type: "state", phase: "connected" } });
  expect(voicePlatform()).toBe("oopz");

  calls.length = 0;
  auto.messages = () => Promise.reject(JSON.stringify({ kind: "unauthorized", message: "OOPZ 凭据失效" }));
  await expect(api.messages("ov1", undefined, { guildId: "og1", platform: "oopz" })).rejects.toBeDefined();
  expect(session.oopz).toBeNull();
  expect(session.me?.id).toBe("k1");
  expect(voice.channelId).toBe("");
  expect(calls.filter((c) => c.cmd === "voice_leave").map((c) => c.args)).toEqual([{ platform: "oopz" }]);

  await enterVoice("kv1");
  onVoiceEvent({ generation: 52, channelId: "kv1", event: { type: "state", phase: "connected" } });
  setOopzSession({ uid: "o2", pid: "1002", name: "oopzer2", avatar: "" });
  await enterWorkspace();
  await flush();
  calls.length = 0;
  expireOopz("OOPZ 再次失效");
  expect(session.oopz).toBeNull();
  expect(session.me?.id).toBe("k1");
  expect(voice.channelId).toBe("kv1");
  expect(voicePlatform()).toBe("kook");
  expect(calls.some((c) => c.cmd === "voice_leave")).toBe(false);

  await logout();
  listenCalls.length = 0;
  unlistenCalls.length = 0;
  auto.messages = () => ({ items: [], end: true });
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await selectGuild("og1");
  await selectChannel("ot1");
  await startMicTest();
  expect(micTest.on).toBe(true);
  expect(gatewayListenCount()).toBe(3);

  openPlatformLogin("kook");
  calls.length = 0;
  await logoutOopz();
  await flush();
  expect(session.phase).toBe("login");
  expect(session.oopz).toBeNull();
  expect(session.guilds).toEqual([]);
  expect(session.messages).toEqual({});
  expect(micTest.on).toBe(false);
  expect(gatewayUnlistenCount()).toBe(3);
  expect(activeGatewayListeners()).toEqual([]);

  listenCalls.length = 0;
  unlistenCalls.length = 0;
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await selectGuild("og1");
  await selectChannel("ot1");
  await enterVoice("ov1");
  onVoiceEvent({ generation: 51, channelId: "ov1", event: { type: "state", phase: "connected" } });
  openPlatformLogin("kook");
  calls.length = 0;
  expireOopz("OOPZ 单端过期");
  await flush();
  expect(session.phase).toBe("login");
  expect(session.loginTarget).toBe("kook");
  expect(session.oopz).toBeNull();
  expect(session.guilds).toEqual([]);
  expect(session.messages).toEqual({});
  expect(session.error).toBe("OOPZ 登录已失效：OOPZ 单端过期");
  expect(voice.channelId).toBe("");
  expect(gatewayUnlistenCount()).toBe(3);
  expect(activeGatewayListeners()).toEqual([]);
  expect(calls.filter((c) => c.cmd === "voice_leave").map((c) => c.args)).toEqual([{ platform: "oopz" }]);
});

test("move_to_channel 校验平台与源频道，不跨平台切换活跃语音", async () => {
  auto.me = () => ({ id: "k1", username: "kooker" });
  auto.voice_join = ({ channelId }) => (channelId === "ov1" ? 61 : 62);

  await enter({ id: "k1", username: "kooker" });
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await flush();
  await flush();
  await selectGuild("og1");
  await selectGuild("kg1");
  await enterVoice("ov1");
  onVoiceEvent({ generation: 61, channelId: "ov1", event: { type: "state", phase: "connected" } });
  expect(voicePlatform()).toBe("oopz");

  calls.length = 0;
  onEvent({ platform: "kook", type: "SYS_MSG", content: { type: "move_to_channel", body: { id: "kv1" } } });
  onEvent({ type: "SYS_MSG", content: { type: "move_to_channel", body: { id: "kv1" } } });
  onEvent({ platform: "oopz", type: "SYS_MSG", content: { type: "move_to_channel", body: { id: "ov2", from: "ov9" } } });
  await flush();
  expect(calls.some((c) => c.cmd === "voice_join")).toBe(false);
  expect(voice.channelId).toBe("ov1");

  onEvent({ platform: "oopz", type: "SYS_MSG", content: { type: "move_to_channel", body: { id: "ov2", from: "ov1" } } });
  await flush();
  expect(calls.filter((c) => c.cmd === "voice_join").map((c) => c.args.channelId)).toEqual(["ov2"]);
});

test("OOPZ shareStart 401 路由到 OOPZ 失效处理并保留 KOOK", async () => {
  auto.me = () => ({ id: "k1", username: "kooker" });
  auto.voice_join = () => 71;

  await enter({ id: "k1", username: "kooker" });
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await flush();
  await flush();
  await selectGuild("og1");
  await enterVoice("ov1");
  onVoiceEvent({ generation: 71, channelId: "ov1", event: { type: "state", phase: "connected" } });

  auto.share_start = () => Promise.reject(JSON.stringify({ kind: "unauthorized", message: "OOPZ 开播鉴权失效" }));
  calls.length = 0;
  await startShare({ kind: "screen", id: "1", pid: 0, primary: true, width: 1920, height: 1080, name: "\\\\.\\DISPLAY1", application: "" }, 720, 30, false);
  expect(session.oopz).toBeNull();
  expect(session.me?.id).toBe("k1");
  expect(session.oopzNotice).toContain("OOPZ 开播鉴权失效");
  expect(calls.filter((c) => c.cmd === "voice_leave").map((c) => c.args)).toEqual([{ platform: "oopz" }]);
});

test("canFollowVoiceMove 对未缓存的 OOPZ 目标频道信任 platformHint 且不误切到 KOOK", async () => {
  auto.me = () => ({ id: "k1", username: "kooker" });
  auto.voice_join = ({ channelId }) => (channelId === "ov1" ? 81 : 82);

  await enter({ id: "k1", username: "kooker" });
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await flush();
  await flush();
  await selectGuild("og1");
  await selectGuild("kg1");
  await enterVoice("ov1");
  onVoiceEvent({ generation: 81, channelId: "ov1", event: { type: "state", phase: "connected" } });
  expect(voicePlatform()).toBe("oopz");
  expect(guildOfAny("ov-uncached")).toBeUndefined();

  calls.length = 0;
  onEvent({ platform: "kook", type: "SYS_MSG", content: { type: "move_to_channel", body: { id: "kv-uncached", from: "ov1" } } });
  await flush();
  expect(calls.some((c) => c.cmd === "voice_join")).toBe(false);

  onEvent({ platform: "oopz", type: "SYS_MSG", content: { type: "move_to_channel", body: { id: "ov-uncached", from: "ov1" } } });
  await flush();
  await flush();
  const join = calls.find((c) => c.cmd === "voice_join");
  expect(join?.args.channelId).toBe("ov-uncached");
  expect(join?.args.platform).toBe("oopz");
});

test("login 阶段未进入 OOPZ 工作区时，resetKook 保留空闲 micTest 且不提前触发 OOPZ 同步", async () => {
  auto.me = () => ({ id: "k1", username: "kooker" });
  expect(await loginKookComplete()).toBe(true);
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await startMicTest();
  expect(micTest.on).toBe(true);
  expect(voice.platform).toBeNull();

  calls.length = 0;
  expire("KOOK 登录提前失效");
  await flush();

  expect(session.phase).toBe("login");
  expect(session.me).toBeNull();
  expect(session.oopz?.uid).toBe("o1");
  expect(micTest.on).toBe(true);
  expect(calls.some((c) => c.cmd === "mic_test" && c.args.on === false)).toBe(false);
  expect(calls.some((c) => c.cmd === "unread")).toBe(false);
  expect(calls.some((c) => c.cmd === "set_active_platform" && c.args.platform === "oopz")).toBe(false);
  expect(calls.some((c) => c.cmd === "account_state")).toBe(false);

  calls.length = 0;
  await enterWorkspace();
  await flush();
  expect(session.phase).toBe("ready");
  expect(calls.some((c) => c.cmd === "unread" && c.args?.platform === "oopz")).toBe(true);
  expect(calls.some((c) => c.cmd === "set_active_platform" && c.args.platform === "oopz")).toBe(true);
});

test("OOPZ secret 无密码语音频道允许点连，已进房后可打开聊天区且不被 leaveHidden 驱逐", async () => {
  auto.voice_join = () => 91;
  auto.channels = () => [
    { id: "ot1", name: "文字厅", kind: "text", rawType: 1, parentId: null, level: 0, limit: 0 },
    {
      id: "ov-secret",
      name: "私密语音",
      kind: "voice",
      rawType: 2,
      parentId: null,
      level: 1,
      limit: 10,
      secret: true,
      hasPassword: false,
      users: [],
    },
  ];
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await selectGuild("og1");

  const ch = groupById("og1", "_0")!.channels.find((c) => c.id === "ov-secret")!;
  expect(voiceBlockIn("og1", "oopz", ch)).toBeNull();
  expect(readableIn("og1", "oopz", ch)).toBe(false);

  calls.length = 0;
  await enterVoice("ov-secret");
  expect(calls.some((c) => c.cmd === "voice_join" && c.args.channelId === "ov-secret")).toBe(true);

  onVoiceEvent({ generation: 91, channelId: "ov-secret", event: { type: "state", phase: "connected" } });
  expect(readableIn("og1", "oopz", ch)).toBe(true);

  await selectChannel("ov-secret");
  expect(ui.target).toEqual({ kind: "channel", guildId: "og1", channelId: "ov-secret" });

  calls.length = 0;
  await loadAccess("og1", true);
  await reloadChannels("og1");
  expect(calls.some((c) => c.cmd === "voice_leave")).toBe(false);
  expect(voice.channelId).toBe("ov-secret");
  expect(voice.phase).toBe("connected");
  expect(ui.target).toEqual({ kind: "channel", guildId: "og1", channelId: "ov-secret" });

  onVoiceEvent({ generation: 91, channelId: "ov-secret", event: { type: "state", phase: "disconnected", reason: "left" } });
  expect(readableIn("og1", "oopz", ch)).toBe(false);
  await reloadChannels("og1");
  expect(ui.target).toEqual({ kind: "channel", guildId: "og1", channelId: "ot1" });
});
