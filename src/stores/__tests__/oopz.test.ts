import { beforeEach, expect, mock, test } from "bun:test";

type Call = { cmd: string; args: any; options?: any };
const calls: Call[] = [];
const listeners = new Map<string, (e: { payload: any }) => void>();
const GATEWAY_CHANNELS = new Set(["gateway://status", "session://expired", "gateway://event"]);
const listenCalls: string[] = [];
const unlistenCalls: string[] = [];
const gatewayListenCount = () => listenCalls.filter((name) => GATEWAY_CHANNELS.has(name)).length;
const gatewayUnlistenCount = () => unlistenCalls.filter((name) => GATEWAY_CHANNELS.has(name)).length;
const activeGatewayListeners = () => [...listeners.keys()].filter((name) => GATEWAY_CHANNELS.has(name));
let auto: Record<string, (args: any, options?: any) => unknown> = {};

mock.module("@tauri-apps/api/core", () => ({
  invoke: (cmd: string, args: any, options?: any) => {
    calls.push({ cmd, args, options });
    const fn = auto[cmd];
    if (!fn) return Promise.resolve(null);
    return Promise.resolve(fn(args, options));
  },
  Channel: class { onmessage: ((b: unknown) => void) | null = null; },
}));

mock.module("@tauri-apps/api/event", () => ({
  listen: async (name: string, cb: (e: { payload: any }) => void) => {
    listenCalls.push(name);
    listeners.set(name, cb);
    return () => {
      unlistenCalls.push(name);
      if (listeners.get(name) === cb) listeners.delete(name);
    };
  },
  emit: async () => {},
}));

const {
  session, enter, loginKookComplete, setOopzSession, enterWorkspace, selectGuild, selectChannel,
  canSend, stageFiles, submit, editMessage, deleteMessage, toggleReaction,
  loadDms, loadDmHistory, openDmWith, syncUnread, readCurrent, liveOf, onEvent,
  onGatewayStatus, reconnectNow, jumpTo, openPlatformLogin, expire, expireOopz,
  logoutKook, logoutOopz, logout, enterVoice, guildOfAny,
} = await import("../session");
const { visited, activated } = await import("../session/nav");
const { Perm } = await import("../../lib/perms");
const { ui } = await import("../ui");
const { api } = await import("../../lib/api");
const { voice, voicePlatform, onVoiceEvent, micTest, startMicTest } = await import("../voice");
const { share, defaultTierFor, resolutionsFor, frameRatesFor, startShare } = await import("../share");
const { modPerms, moveToVoice, isMe } = await import("../moderation");

const flush = () => new Promise((r) => setTimeout(r, 0));

function setupOopzAuto(extra?: Record<string, (args: any, options?: any) => unknown>) {
  auto = {
    guilds: ({ platform } = {}) =>
      platform === "oopz"
        ? [{ id: "og1", name: "Oopz域", icon: "" }]
        : [{ id: "kg1", name: "Kook服", icon: "" }],
    channels: ({ guildId }) =>
      guildId === "og1"
        ? [
            { id: "ot1", name: "文字厅", kind: "text", rawType: 1, parentId: null, level: 0, limit: 0 },
            { id: "ov1", name: "开黑房", kind: "voice", rawType: 2, parentId: null, level: 1, limit: 10, users: [{ id: "ou2", username: "队友", nickname: "队友", identifyNum: "2002", avatar: "", live: null, pid: "2002" }] },
            { id: "ov2", name: "二号房", kind: "voice", rawType: 2, parentId: null, level: 2, limit: 10, users: [] },
          ]
        : [
            { id: "kt1", name: "综合", kind: "text", rawType: 1, parentId: null, level: 0, limit: 0 },
            { id: "kv1", name: "语音", kind: "voice", rawType: 2, parentId: null, level: 1, limit: 0, users: [] },
          ],
    guild_access: ({ guildId }) => ({
      guildId,
      ownerId: "owner",
      master: false,
      myRoles: [1],
      roles: [{ id: 1, name: "成员", color: 0, position: 1, hoist: false, permissions: Perm.VIEW | Perm.SEND | Perm.REACT | Perm.VOICE_CONNECT | Perm.VOICE_MANAGE | Perm.SERVER_MUTE | Perm.SERVER_DEAFEN | Perm.KICK | Perm.BAN }],
    }),
    messages: () => ({ items: [], end: true }),
    dm_messages: () => ({ items: [], end: true }),
    unread: () => [],
    dm_chats: () => ({ items: [], page: 1, pageTotal: 1, total: 0 }),
    ...extra,
  };
}

beforeEach(async () => {
  calls.length = 0;
  listeners.clear();
  setupOopzAuto();
  await logout();
  listenCalls.length = 0;
  unlistenCalls.length = 0;
});

test("OOPZ 语音频道可切换进入文字聊天，收发、编辑、撤回与表态均带平台上下文", async () => {
  setOopzSession({ uid: "o1", pid: "1001", name: "我自己", avatar: "" });
  await enterWorkspace();

  expect(calls.some((c) => c.cmd === "set_active_platform" && c.args.platform === "oopz")).toBe(true);
  await selectChannel("ov1");
  expect(ui.target).toEqual({ kind: "channel", guildId: "og1", channelId: "ov1" });
  expect(canSend()).toBe(true);
  expect(calls.some((c) => c.cmd === "messages" && c.args.channelId === "ov1" && c.args.guildId === "og1" && c.args.platform === "oopz")).toBe(true);

  auto.send_message = () => ({ id: "om1", msg_id: "om1", msg_timestamp: 5000, raw_timestamp: "5000999", platform: "oopz", guild_id: "og1" });
  expect(submit(ui.target, "开麦吗")).toBe(true);
  await flush();

  const sendCall = calls.find((c) => c.cmd === "send_message")!;
  expect(sendCall.args).toEqual({ channelId: "ov1", kind: 1, content: "开麦吗", guildId: "og1", platform: "oopz" });
  expect(session.messages.ov1?.[0]).toMatchObject({ id: "om1", rawTimestamp: "5000999", platform: "oopz", guildId: "og1" });

  expect(await editMessage("ov1", "om1", "改个标题")).toBe(true);
  expect(calls.find((c) => c.cmd === "update_message")?.args).toEqual({
    msgId: "om1", content: "改个标题", guildId: "og1", channelId: "ov1", rawTimestamp: "5000999", platform: "oopz",
  });

  expect(await toggleReaction("ov1", "om1", { id: "👍", name: "👍" }, true)).toBe(true);
  expect(calls.find((c) => c.cmd === "reaction")?.args).toEqual({
    msgId: "om1", emoji: "👍", add: true, guildId: "og1", channelId: "ov1", anchorId: "o1", platform: "oopz",
  });

  expect(await deleteMessage("ov1", "om1")).toBe(true);
  expect(calls.find((c) => c.cmd === "delete_message")?.args).toEqual({
    msgId: "om1", guildId: "og1", channelId: "ov1", rawTimestamp: "5000999", platform: "oopz",
  });
});

test("OOPZ 拒绝非图片附件并在上传图片时注入 x-platform 头", async () => {
  setOopzSession({ uid: "o1", pid: "1001", name: "我自己", avatar: "" });
  await enterWorkspace();

  const txt = new File(["hello"], "doc.txt", { type: "text/plain" });
  const png = new File([new Uint8Array([1, 2, 3])], "pic.png", { type: "image/png" });
  const errs = stageFiles(ui.target, [txt, png]);
  expect(errs).toEqual(["doc.txt：OOPZ 仅支持发送图片"]);

  auto.upload = () => ({ url: "https://cos/pic.png" });
  auto.send_message = () => ({ id: "om2", msg_id: "om2", msg_timestamp: 6000, raw_timestamp: "6000123" });
  expect(submit(ui.target, "")).toBe(true);
  await flush();

  const up = calls.find((c) => c.cmd === "upload")!;
  expect(up.options?.headers?.["x-platform"]).toBe("oopz");
  expect(calls.find((c) => c.cmd === "send_message")?.args).toEqual({
    channelId: "ot1", kind: 2, content: "https://cos/pic.png", guildId: "og1", platform: "oopz",
  });
});

test("OOPZ 未读过滤 read-only 空频道标已读传 0", async () => {
  auto.unread = () => [
    { guildId: "og1", channelId: "ot1", unread: false, mentions: 0, readAt: 0 },
    { guildId: "og1", channelId: "ov1", unread: true, mentions: 0, readAt: 0 },
  ];
  setOopzSession({ uid: "o1", pid: "1001", name: "我自己", avatar: "" });
  await enterWorkspace();
  await syncUnread();

  expect(session.unread.ot1).toBeUndefined();
  expect(session.unread.ov1).toEqual({ guildId: "og1", unread: true, mentions: 0, readAt: 0 });

  await selectChannel("ov1");
  readCurrent();
  await flush();
  expect(calls.some((c) => c.cmd === "mark_read" && c.args.channelId === "ov1" && c.args.msgId === "0" && c.args.guildId === "og1" && c.args.platform === "oopz")).toBe(true);
});

test("双登私信隔离同 ID 联系人与新消息气泡判定", async () => {
  auto.me = () => ({ id: "k1", username: "kooker" });
  auto.dm_chats = ({ platform } = {}) =>
    platform === "oopz"
      ? { items: [{ code: "odm-1", target: { id: "u1", username: "oopz友", nickname: "oopz友", identifyNum: "1", avatar: "", online: true, bot: false, system: false }, preview: "o", latestAt: 200, readAt: 0, unread: 0 }], page: 1, pageTotal: 1, total: 1 }
      : { items: [{ code: "kdm-1", target: { id: "u1", username: "kook友", nickname: "kook友", identifyNum: "2", avatar: "", online: true, bot: false, system: false }, preview: "k", latestAt: 100, readAt: 0, unread: 0 }], page: 1, pageTotal: 1, total: 1 };

  await enter({ id: "k1", username: "kooker" });
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await flush();
  await flush();
  await loadDms();

  expect(session.dmByUser.u1).toBe("kdm-1");
  expect(session.dmByUser["oopz:u1"]).toBe("odm-1");
  expect(session.dms.map((d) => [d.code, d.platform ?? "kook"])).toEqual([["odm-1", "oopz"], ["kdm-1", "kook"]]);

  await loadDmHistory("odm-1");
  onEvent({
    platform: "oopz", channelType: "PERSON", type: "PRIVATE_MSG", msgId: "pm1", msgTimestamp: 300,
    fromUserId: "o1",
    content: { type: 1, content: "自发同步" },
    extra: { type: 1, code: "odm-1", raw_timestamp: "300999", author: { id: "o1", username: "oopzer" } },
  });
  expect(session.dms.find((d) => d.code === "odm-1")?.unread).toBe(0);
  expect(session.messages["dm:odm-1"]?.[0]?.rawTimestamp).toBe("300999");

  auto.open_dm = () => ({ code: "odm-2", target: { id: "ou2", username: "新友", nickname: "新友", identifyNum: "", avatar: "", online: true, bot: false, system: false }, preview: "", latestAt: 0, readAt: 0, unread: 0 });
  await openDmWith("ou2", "oopz");
  expect(calls.find((c) => c.cmd === "open_dm")?.args).toEqual({ userId: "ou2", platform: "oopz" });
  expect(session.dmByUser["oopz:ou2"]).toBe("odm-2");
});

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
  const { enterVoice } = await import("../session");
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

  const { onVoiceEvent } = await import("../voice");
  onVoiceEvent({ generation: 11, channelId: "ov1", event: { type: "state", phase: "connected" } });
  onVoiceEvent({ generation: 11, channelId: "ov1", event: { type: "state", phase: "disconnected", reason: "replaced" } });
  calls.length = 0;
  onEvent({ platform: "oopz", type: "SYS_MSG", content: { type: "move_to_channel", body: { id: "ov2", area: "og1", from: "ov1" } } });
  await flush();
  expect(calls.some((c) => c.cmd === "voice_join" && c.args.channelId === "ov2" && c.args.platform === "oopz")).toBe(true);
});

test("双登下退出 KOOK 保留 OOPZ 语音、消息、私信与网关监听，session://expired 按账号隔离", async () => {
  auto.me = () => ({ id: "k1", username: "kooker" });
  auto.voice_join = () => 22;
  auto.dm_chats = ({ platform } = {}) =>
    platform === "oopz"
      ? { items: [{ code: "odm-1", target: { id: "ou9", username: "友9", nickname: "友9", identifyNum: "", avatar: "", online: true, bot: false, system: false }, preview: "hi", latestAt: 10, readAt: 0, unread: 1 }], page: 1, pageTotal: 1, total: 1 }
      : { items: [{ code: "kdm-1", target: { id: "ku9", username: "k友", nickname: "k友", identifyNum: "", avatar: "", online: true, bot: false, system: false }, preview: "yo", latestAt: 9, readAt: 0, unread: 1 }], page: 1, pageTotal: 1, total: 1 };

  await enter({ id: "k1", username: "kooker" });
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await flush();
  await flush();
  await loadDms();
  await selectGuild("og1");
  await selectChannel("ov1");
  const { enterVoice } = await import("../session");
  await enterVoice("ov1");

  onEvent({
    platform: "oopz", channelType: "GROUP", type: "CHANNEL_MSG", msgId: "keep1", msgTimestamp: 500,
    toUserId: "ov1", fromUserId: "ou9", content: { type: 1, content: "留下" },
    extra: { type: 1, guild_id: "og1", author: { id: "ou9", username: "友9" } },
  });

  await logoutKook();
  expect(session.phase).toBe("ready");
  expect(session.me).toBeNull();
  expect(session.oopz?.uid).toBe("o1");
  expect(voice.channelId).toBe("ov1");
  expect(voicePlatform()).toBe("oopz");
  expect(session.messages.ov1?.some((m) => m.id === "keep1")).toBe(true);
  expect(session.dms.map((d) => d.code)).toEqual(["odm-1"]);
  expect(listeners.has("gateway://event")).toBe(true);

  await enter({ id: "k1", username: "kooker" });
  calls.length = 0;
  auto.set_active_platform = () => Promise.reject(JSON.stringify({ kind: "not_sent", message: "探测失败" }));
  listeners.get("session://expired")?.({ payload: { platform: "oopz", message: "OOPZ 登录失效" } });
  await flush();
  expect(calls.some((c) => c.cmd === "set_active_platform" && c.args.platform === "oopz")).toBe(false);
  expect(session.me?.id).toBe("k1");
  expect(session.oopz).toBeNull();
  expect(session.oopzNotice).toContain("OOPZ 登录失效");
});

test("结构化 session://expired 直接隔离双登账号且不探测 set_active_platform", async () => {
  auto.me = () => ({ id: "k1", username: "kooker" });
  await enter({ id: "k1", username: "kooker" });
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await flush();
  await flush();

  calls.length = 0;
  auto.set_active_platform = () => Promise.reject(JSON.stringify({ kind: "not_sent", message: "探测失败" }));
  listeners.get("session://expired")?.({ payload: "未指定平台字符串" });
  expect(session.me?.id).toBe("k1");
  expect(session.oopz?.uid).toBe("o1");
  expect(calls.some((c) => c.cmd === "set_active_platform")).toBe(false);

  listeners.get("session://expired")?.({ payload: { platform: "kook", message: "KOOK 凭据过期" } });
  expect(session.me).toBeNull();
  expect(session.oopz?.uid).toBe("o1");
  expect(session.phase).toBe("ready");
  expect(session.notice).toContain("KOOK 凭据过期");
  expect(calls.some((c) => c.cmd === "set_active_platform" && c.args.platform === "kook")).toBe(false);

  listeners.get("session://expired")?.({ payload: "OOPZ 单端失效" });
  expect(session.oopz).toBeNull();
  expect(session.phase).toBe("login");
  expect(session.oopzNotice).toContain("OOPZ 单端失效");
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

  const { enterVoice } = await import("../session");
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

test("OOPZ 已登录时启动 KOOK 网关不销毁已有监听并保留 OOPZ 事件接收", async () => {
  auto.me = () => ({ id: "k1", username: "kooker" });
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await flush();
  await selectGuild("og1");
  await selectChannel("ot1");
  const oopzEventCb = listeners.get("gateway://event");
  expect(gatewayListenCount()).toBe(3);
  expect(gatewayUnlistenCount()).toBe(0);
  expect(visited.has("og1")).toBe(true);

  await enter({ id: "k1", username: "kooker" });
  expect(gatewayUnlistenCount()).toBe(0);
  expect(gatewayListenCount()).toBe(3);
  expect(listeners.get("gateway://event")).toBe(oopzEventCb);
  expect(visited.has("og1")).toBe(true);
  expect(activated.size).toBe(0);

  listeners.get("gateway://event")?.({
    payload: {
      platform: "oopz", channelType: "GROUP", type: "CHANNEL_MSG", msgId: "oopz-live-1", msgTimestamp: 900,
      toUserId: "ot1", fromUserId: "ou2", content: { type: 1, content: "仍可收消息" },
      extra: { type: 1, guild_id: "og1", author: { id: "ou2", username: "队友" } },
    },
  });
  expect(session.messages.ot1?.some((m) => m.id === "oopz-live-1")).toBe(true);
});

test("OOPZ 引用跳转未加载原消息时干净失败且不标记 quoteGone", async () => {
  auto.messages = () => ({
    items: [
      { id: "om1", rong_id: "om1", platform: "oopz", type: 1, content: "早消息", create_at: 100, author: { id: "ou2", username: "队友" } },
      { id: "om2", rong_id: "om2", platform: "oopz", type: 1, content: "回早消息", create_at: 200, author: { id: "o1", username: "我自己" }, quote: { id: "om1", rong_id: "om1", type: 1, content: "早消息", author: { id: "ou2", username: "队友" } } },
      { id: "om3", rong_id: "om3", platform: "oopz", type: 1, content: "回未加载", create_at: 300, author: { id: "o1", username: "我自己" }, quote: { id: "om-unloaded", rong_id: "om-unloaded", type: 1, content: "未加载", author: { id: "ou2", username: "队友" } } },
    ],
    end: false,
  });
  setOopzSession({ uid: "o1", pid: "1001", name: "我自己", avatar: "" });
  await enterWorkspace();
  await selectChannel("ot1");

  calls.length = 0;
  expect(await jumpTo("ot1", "om-unloaded")).toBe("failed");
  expect(session.error).toBe("请向上翻页加载更早消息");
  expect(calls.some((c) => c.cmd === "locate_message")).toBe(false);
  expect(session.messages.ot1?.find((m) => m.id === "om3")?.quote?.gone).toBeUndefined();

  expect(await jumpTo("ot1", "om1")).toBe("shown");
  expect(session.focus).toMatchObject({ channelId: "ot1", id: "om1" });
});

test("OOPZ 私信空 user_id 表情回应安全更新计数且不改动 me", async () => {
  auto.dm_chats = () => ({
    items: [{ code: "odm-1", target: { id: "ou2", username: "队友", nickname: "队友", identifyNum: "", avatar: "", online: true, bot: false, system: false }, preview: "hi", latestAt: 20, readAt: 0, unread: 0 }],
    page: 1,
    pageTotal: 1,
    total: 1,
  });
  auto.dm_messages = () => ({
    items: [
      { id: "dm-m1", rong_id: "dm-m1", platform: "oopz", type: 1, content: "one", create_at: 10, author: { id: "ou2", username: "队友" } },
      { id: "dm-m2", rong_id: "dm-m2", platform: "oopz", type: 1, content: "two", create_at: 20, author: { id: "o1", username: "我自己" }, reactions: [{ emoji: { id: "👍", name: "👍" }, count: 1, me: true }] },
    ],
    end: true,
  });

  setOopzSession({ uid: "o1", pid: "1001", name: "我自己", avatar: "" });
  await enterWorkspace();
  await loadDmHistory("odm-1");

  const dmReact = (type: "private_add_reaction" | "private_delete_reaction", msgId: string, userId = "") =>
    onEvent({
      platform: "oopz",
      type: "SYS_MSG",
      content: { type, body: { code: "odm-1", rong_id: msgId, msg_id: msgId, user_id: userId, emoji: { id: "👍", name: "👍" } } },
    });

  dmReact("private_add_reaction", "dm-m1", "");
  dmReact("private_add_reaction", "dm-m1", "");
  expect(session.messages["dm:odm-1"]?.[0]?.reactions).toMatchObject([{ id: "👍", count: 2, me: false }]);

  dmReact("private_delete_reaction", "dm-m1", "");
  expect(session.messages["dm:odm-1"]?.[0]?.reactions).toMatchObject([{ id: "👍", count: 1, me: false }]);

  dmReact("private_delete_reaction", "dm-m1", "");
  expect(session.messages["dm:odm-1"]?.[0]?.reactions).toEqual([]);

  dmReact("private_add_reaction", "dm-m2", "");
  expect(session.messages["dm:odm-1"]?.[1]?.reactions).toMatchObject([{ id: "👍", count: 2, me: true }]);
  dmReact("private_delete_reaction", "dm-m2", "");
  expect(session.messages["dm:odm-1"]?.[1]?.reactions).toMatchObject([{ id: "👍", count: 1, me: true }]);
});

test("login 阶段保留活跃 OOPZ 工作区、监听、网关与语音，KOOK 失效或退出后可恢复", async () => {
  auto.me = () => ({ id: "k1", username: "kooker" });
  auto.voice_join = () => 41;
  auto.dm_chats = ({ platform } = {}) =>
    platform === "oopz"
      ? { items: [{ code: "odm-1", target: { id: "ou9", username: "友9", nickname: "友9", identifyNum: "", avatar: "", online: true, bot: false, system: false }, preview: "hi", latestAt: 10, readAt: 0, unread: 0 }], page: 1, pageTotal: 1, total: 1 }
      : { items: [{ code: "kdm-1", target: { id: "ku9", username: "k友", nickname: "k友", identifyNum: "", avatar: "", online: true, bot: false, system: false }, preview: "yo", latestAt: 9, readAt: 0, unread: 0 }], page: 1, pageTotal: 1, total: 1 };

  await enter({ id: "k1", username: "kooker" });
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await flush();
  await flush();
  await loadDms();
  await selectGuild("og1");
  await selectChannel("ov1");
  onGatewayStatus({ state: "ready", platform: "oopz", kind: "new" });
  await flush();
  await enterVoice("ov1");
  onVoiceEvent({ generation: 41, channelId: "ov1", event: { type: "state", phase: "connected" } });
  const oopzCb = listeners.get("gateway://event");

  openPlatformLogin("kook");
  expect(session.phase).toBe("login");
  expect(session.loginTarget).toBe("kook");

  calls.length = 0;
  expire("KOOK 登录失效");
  expect(session.phase).toBe("login");
  expect(session.loginTarget).toBe("kook");
  expect(session.me).toBeNull();
  expect(session.oopz?.uid).toBe("o1");
  expect(session.guilds.map((g) => g.id)).toEqual(["og1"]);
  expect(session.dms.map((d) => d.code)).toEqual(["odm-1"]);
  expect(session.gateways.oopz.status).toBe("online");
  expect(voice.channelId).toBe("ov1");
  expect(voicePlatform()).toBe("oopz");
  expect(gatewayUnlistenCount()).toBe(0);
  expect(listeners.get("gateway://event")).toBe(oopzCb);
  expect(calls.some((c) => c.cmd === "voice_leave")).toBe(false);

  onEvent({
    platform: "oopz", channelType: "GROUP", type: "CHANNEL_MSG", msgId: "login-keep-1", msgTimestamp: 700,
    toUserId: "ov1", fromUserId: "ou9", content: { type: 1, content: "仍在房间" },
    extra: { type: 1, guild_id: "og1", author: { id: "ou9", username: "友9" } },
  });
  expect(session.messages.ov1?.some((m) => m.id === "login-keep-1")).toBe(true);

  await enterWorkspace();
  expect(session.phase).toBe("ready");
  expect(session.loginTarget).toBeNull();
  expect(voice.channelId).toBe("ov1");

  await enter({ id: "k2", username: "kooker2" });
  openPlatformLogin("oopz");
  calls.length = 0;
  await logoutKook();
  expect(session.phase).toBe("login");
  expect(session.loginTarget).toBe("oopz");
  expect(session.me).toBeNull();
  expect(session.oopz?.uid).toBe("o1");
  expect(session.guilds.map((g) => g.id)).toEqual(["og1"]);
  expect(voice.channelId).toBe("ov1");
  expect(voicePlatform()).toBe("oopz");
  expect(gatewayUnlistenCount()).toBe(0);
  expect(calls.some((c) => c.cmd === "voice_leave")).toBe(false);

  await enterWorkspace();
  expect(session.phase).toBe("ready");
  expect(session.guilds.map((g) => g.id)).toEqual(["og1"]);
  expect(voice.channelId).toBe("ov1");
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
