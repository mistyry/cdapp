import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  VIEW,
  SEND,
  CONNECT,
  access,
  auto,
  calls,
  flush,
  hold,
  installSessionMocks,
  peer,
  pending,
  pg,
  raw,
  release,
  resetKookSession,
  vraw,
  withOw,
} from "./helpers/sessionFixture";

installSessionMocks();

const {
  enterVoice, voiceBlock, pwPrompt, cancelPassword, session, setSession, selectGuild,
  selectChannel, openDm, send, canSend, logout, loadOlder, loadHistory, onGatewayStatus,
  onEvent, sendBlock, SEND_BLOCK_TEXT, isChatChannel, loadAccess, canEdit,
  canReact, submit, readCurrent, liveOf,
} = await import("../session");
const { ACCESS_TTL } = await import("../session/access");
const { reloadChannels } = await import("../session/nav");
const { modPerms, anyMod, moveTargets, setServerMute } = await import("../moderation");
const { ui, setUi } = await import("../ui");
const vs = await import("../voice");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const ev = (generation: number, event: import("../voice").VoiceEvent, channelId = "V1") =>
  vs.onVoiceEvent({ generation, channelId, event });
const sys = (type: string, body: unknown) => onEvent({ type: "SYS_MSG", content: JSON.stringify({ type, body }) });
const push = (channelId: string, msgId: string, at = 99) =>
  onEvent({ type: "CHANNEL_MSG", channelType: "GROUP", toUserId: channelId, msgId, msgTimestamp: at, fromUserId: "u", content: JSON.stringify({ content: msgId }), extra: { author: { id: "u" } } });

test("无 VIEW 的语音、无 CONNECT 的语音不申请令牌，可连接时才加入", async () => {
  auto.voice_join = () => 1;
  auto.channels = () => [raw("A-t1", "t1"), vraw("V-hide", [{ roleId: 0, allow: 0, deny: VIEW }]), vraw("V-noc", [{ roleId: 0, allow: 0, deny: CONNECT }]), vraw("V-ok")];
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: VIEW | SEND | CONNECT });
  await selectGuild("A");
  expect(voiceBlock("V-hide")).toBe("denied");
  expect(voiceBlock("V-noc")).toBe("denied");
  await enterVoice("V-hide");
  await enterVoice("V-noc");
  expect(calls.some((c) => c.cmd === "voice_join")).toBe(false);
  await enterVoice("V-ok");
  expect(calls.filter((c) => c.cmd === "voice_join").map((c) => c.args.channelId)).toEqual(["V-ok"]);
  await vs.leaveVoice();
});

test("依据未就绪时不加入语音", async () => {
  auto.channels = () => [raw("A-t1", "t1"), vraw("V-ok")];
  hold.add("guild_access");
  const p = selectGuild("A");
  await flush();
  const j = enterVoice("V-ok");
  await flush();
  while (pending.some((x) => x.cmd === "guild_access")) release("guild_access", Promise.reject("x"));
  await p;
  for (let i = 0; i < 5; i++) {
    await flush();
    while (pending.some((x) => x.cmd === "guild_access")) release("guild_access", Promise.reject("x"));
  }
  await j;
  expect(voiceBlock("V-ok")).toBe("failed");
  expect(calls.some((c) => c.cmd === "voice_join")).toBe(false);
});

test("权限依据加载失败后加入语音前重新加载，成功即加入", async () => {
  auto.voice_join = () => 1;
  auto.channels = () => [raw("A-t1", "t1"), vraw("V-ok")];
  hold.add("guild_access");
  const p = selectGuild("A");
  await flush();
  release("guild_access", Promise.reject("x"));
  await p;
  expect(voiceBlock("V-ok")).toBe("failed");
  hold.clear();
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: VIEW | SEND | CONNECT });
  await enterVoice("V-ok");
  expect(calls.filter((c) => c.cmd === "voice_join").map((c) => c.args.channelId)).toEqual(["V-ok"]);
  await vs.leaveVoice();
});

test("未进入过的服务器或未知频道，加入语音交由后端补取权限依据", async () => {
  auto.voice_join = () => 1;
  await enterVoice("V-elsewhere");
  expect(calls.filter((c) => c.cmd === "voice_join").map((c) => c.args.channelId)).toEqual(["V-elsewhere"]);
  await vs.leaveVoice();
});

test("未加载服务器的语音频道，加入前取回频道列表，成员 live 状态可见", async () => {
  auto.voice_join = () => 1;
  auto.channel_guild = () => "B";
  auto.channels = ({ guildId }) => (guildId === "B" ? [raw("B-t1", "t1"), vraw("B-v", [], { users: [{ id: "u1", nickname: "u1", live_info: { in_live: true, resolution: 1080 } }] })] : []);
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: VIEW | SEND | CONNECT });
  openDm();
  await enterVoice("B-v");
  expect(calls.filter((c) => c.cmd === "channel_guild").map((c) => c.args.channelId)).toEqual(["B-v"]);
  expect(calls.filter((c) => c.cmd === "voice_join").map((c) => c.args.channelId)).toEqual(["B-v"]);
  expect(liveOf("B-v", "u1")).toMatchObject({ resolution: 1080 });
  expect(ui.view).toBe("dm");
  await vs.leaveVoice();
});

test("未加入的服务器的频道仍交由后端补取，不加载频道列表", async () => {
  auto.voice_join = () => 1;
  auto.channel_guild = () => "Z";
  await enterVoice("Z-v");
  expect(calls.some((c) => c.cmd === "channels")).toBe(false);
  expect(calls.filter((c) => c.cmd === "voice_join").map((c) => c.args.channelId)).toEqual(["Z-v"]);
  await vs.leaveVoice();
});

test("已连接语音失去 CONNECT 后结束会话，不提供重新加入", async () => {
  auto.voice_join = () => 1;
  auto.channels = () => [raw("A-t1", "t1"), vraw("V-ok")];
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: VIEW | SEND | CONNECT });
  await selectGuild("A");
  await enterVoice("V-ok");
  ev(1, { type: "state", phase: "connected" }, "V-ok");
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: VIEW | SEND });
  await loadAccess("A", true);
  await flush();
  expect(calls.some((c) => c.cmd === "voice_leave")).toBe(true);
  expect(vs.voice.reason).toBe("revoked");
  expect(vs.canRejoin()).toBe(false);
});

test("密码频道：服务端记住时直接加入，40310 才提示，错误密码另行说明，取消不重试", async () => {
  let gen = 0;
  auto.voice_join = () => ++gen;
  auto.channels = () => [raw("A-t1", "t1"), vraw("V-pw", [], { hasPassword: true })];
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: VIEW | SEND | CONNECT });
  await selectGuild("A");
  await enterVoice("V-pw");
  expect(calls.find((c) => c.cmd === "voice_join")?.args.password).toBeNull();
  expect(pwPrompt.channelId).toBe("");
  ev(gen, { type: "state", phase: "disconnected", reason: "password" }, "V-pw");
  expect(pwPrompt).toMatchObject({ channelId: "V-pw", error: null });
  await enterVoice("V-pw", "bad");
  expect(calls.filter((c) => c.cmd === "voice_join").slice(-1)[0]?.args.password).toBe("bad");
  ev(gen, { type: "state", phase: "disconnected", reason: "password" }, "V-pw");
  expect(pwPrompt).toMatchObject({ channelId: "V-pw", error: "密码错误" });
  cancelPassword();
  ev(gen, { type: "state", phase: "disconnected", reason: "password" }, "V-pw");
  expect(pwPrompt.channelId).toBe("");
});

test("连续点击两个语音频道，只加入后点击的频道；取消密码后进行中的加入作废", async () => {
  auto.voice_join = () => 1;
  auto.channels = () => [raw("A-t1", "t1"), vraw("V1"), vraw("V2", [], { hasPassword: true })];
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: VIEW | SEND | CONNECT });
  await selectGuild("A");
  const now = Date.now;
  Date.now = () => now() + ACCESS_TTL + 1;
  try {
    hold.add("guild_access");
    const a = enterVoice("V1");
    const b = enterVoice("V2");
    await flush();
    while (pending.some((x) => x.cmd === "guild_access")) release("guild_access", access("A", { everyone: VIEW | SEND | CONNECT }));
    await a;
    await b;
    expect(calls.filter((c) => c.cmd === "voice_join").map((c) => c.args.channelId)).toEqual(["V2"]);
  } finally {
    Date.now = now;
    hold.clear();
  }
  await vs.leaveVoice();
});

test("无 CONNECT 的密码频道不弹出密码框也不申请令牌；其他频道的 40310 不弹出", async () => {
  auto.voice_join = ({ channelId }) => (channelId === "V1" ? 1 : 2);
  auto.channels = () => [raw("A-t1", "t1"), vraw("Vno", [{ roleId: 0, allow: 0, deny: CONNECT }], { hasPassword: true }), vraw("V1", [], { hasPassword: true }), vraw("V2", [], { hasPassword: true })];
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: VIEW | SEND | CONNECT });
  await selectGuild("A");
  await enterVoice("Vno");
  expect(calls.some((c) => c.cmd === "voice_join")).toBe(false);
  expect(pwPrompt.channelId).toBe("");
  await enterVoice("V1");
  await enterVoice("V2");
  ev(1, { type: "state", phase: "disconnected", reason: "password" }, "V1");
  expect(pwPrompt.channelId).toBe("");
  ev(2, { type: "state", phase: "disconnected", reason: "password" }, "V2");
  expect(pwPrompt.channelId).toBe("V2");
  cancelPassword();
});

test("被移动到其他语音频道时加入目标频道，未在语音或已在目标时忽略", async () => {
  auto.voice_join = ({ channelId }) => (channelId === "V-a" ? 1 : 2);
  auto.channels = () => [raw("A-t1", "t1"), vraw("V-a"), vraw("V-b")];
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: VIEW | SEND | CONNECT });
  await selectGuild("A");
  sys("move_to_channel", { id: "V-b" });
  await flush();
  expect(calls.some((c) => c.cmd === "voice_join")).toBe(false);
  await enterVoice("V-a");
  ev(1, { type: "state", phase: "connected" }, "V-a");
  sys("move_to_channel", { id: "V-a" });
  await flush();
  expect(calls.filter((c) => c.cmd === "voice_join").length).toBe(1);
  sys("move_to_channel", { id: "V-b" });
  await flush();
  await flush();
  expect(calls.filter((c) => c.cmd === "voice_join").map((c) => c.args.channelId)).toEqual(["V-a", "V-b"]);
  await vs.leaveVoice();
});

test("管理权限按语音频道有效权限判断，频道覆盖可拒绝", async () => {
  const VM = 1 << 16, MUTE = 1 << 25, DEAF = 1 << 24;
  auto.channels = () => [raw("A-t1", "t1"), vraw("V-a"), vraw("V-b", [{ roleId: 0, allow: 0, deny: VM | MUTE }]), vraw("V-hide", [{ roleId: 0, allow: 0, deny: VIEW }])];
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: VIEW | CONNECT | VM | MUTE | (DEAF + 2 ** 32) });
  await selectGuild("A");
  expect(modPerms("V-a")).toEqual({ voiceManage: true, mute: true, deafen: true, kick: false, ban: false });
  expect(modPerms("V-b")).toEqual({ voiceManage: false, mute: false, deafen: true, kick: false, ban: false });
  expect(anyMod(modPerms("V-b"))).toBe(true);
  expect(moveTargets("V-a").map((c) => c.id)).toEqual(["V-b"]);
});

test("服务器闭麦与静音成功后更新成员，失败返回原因", async () => {
  auto.voice_join = () => 1;
  auto.channels = () => [raw("A-t1", "t1"), vraw("V-a")];
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: VIEW | CONNECT });
  await selectGuild("A");
  await vs.joinVoice("V-a");
  ev(1, { type: "joined", me: peer("me"), peers: [peer("u1")] }, "V-a");
  expect(await setServerMute("V-a", "u1", "mute", true)).toBeNull();
  expect(calls.find((c) => c.cmd === "guild_mute")!.args).toEqual({ guildId: "A", userId: "u1", kind: "mute", on: true });
  expect(vs.voice.peers[0].serverMute).toBe(true);
  ev(1, { type: "peer_changed", patch: { id: "u1", serverDeafen: true } }, "V-a");
  expect(vs.voice.peers[0].serverDeafen).toBe(true);
  auto.guild_mute = () => { throw new Error("你没有权限进行此操作"); };
  expect(await setServerMute("V-a", "u1", "deafen", false)).toContain("没有权限");
  expect(vs.voice.peers[0].serverDeafen).toBe(true);
  await vs.leaveVoice();
});

test("KOOK 语音频道文字聊天：未加入跳过自动选中、拦截发言与 403 拉取，加入后可收发改删并标已读", async () => {
  auto.guild_access = ({ guildId }) => ({
    ...access(guildId, { everyone: VIEW | SEND | CONNECT | (1 << 18) }),
    defaultChannelId: "A-voice",
  });
  auto.channels = () => [raw("A-voice", "语音频道", 2), raw("A-t1", "综合", 1)];
  auto.voice_join = () => 91;

  await selectGuild("A");
  const voiceCh = session.guilds[0]!.groups[0]!.channels[0]!;
  expect(isChatChannel(session.guilds[0]!, voiceCh)).toBe(true);
  expect(ui.target).toEqual({ kind: "channel", guildId: "A", channelId: "A-t1" });

  setUi("lastChannel", "A", "A-voice");
  await selectGuild("B");
  await selectGuild("A");
  expect(ui.target).toEqual({ kind: "channel", guildId: "A", channelId: "A-t1" });

  const unjoinedTarget = { kind: "channel", guildId: "A", channelId: "A-voice" } as const;
  expect(sendBlock(unjoinedTarget)).toBe("voice");
  expect(SEND_BLOCK_TEXT.voice).toBe("加入语音频道后才能发言");
  expect(SEND_BLOCK_TEXT.voice).not.toMatch(/[，,()（）·]/);
  expect(canSend(unjoinedTarget)).toBe(false);
  expect(send(unjoinedTarget, "未入房消息")).toBe(false);

  calls.length = 0;
  await loadHistory("A-voice");
  expect(calls.some((c) => c.cmd === "messages" && c.args.channelId === "A-voice")).toBe(false);
  expect(session.error).toBeNull();

  auto.channels = () => [raw("A-voice", "语音频道", 2)];
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: VIEW | SEND | CONNECT | (1 << 18) });
  await selectGuild("B");
  setUi("lastChannel", "A", "A-voice");
  await selectGuild("A");
  expect(ui.target).toEqual({ kind: "none" });

  await enterVoice("A-voice");
  ev(91, { type: "state", phase: "connected" }, "A-voice");
  auto.messages = () => pg([{ id: "v0", rong_id: "v0", type: 9, content: "历史消息", create_at: 100, author: { id: "u2", username: "队友" } }], false);
  await selectChannel("A-voice");
  expect(ui.target).toEqual(unjoinedTarget);
  expect(sendBlock()).toBeNull();
  expect(canSend()).toBe(true);
  expect(session.messages["A-voice"]?.map((m) => m.id)).toEqual(["v0"]);

  setSession("unread", "A-voice", { guildId: "A", unread: true, mentions: 0, readAt: 0 });
  readCurrent();
  await flush();
  expect(calls.some((c) => c.cmd === "mark_read" && c.args.channelId === "A-voice" && c.args.msgId === "v0")).toBe(true);

  auto.send_message = () => ({ msg_id: "v1", msg_timestamp: 200 });
  expect(submit(ui.target, "语音房发言")).toBe(true);
  await flush();
  expect(calls.some((c) => c.cmd === "send_message" && c.args.channelId === "A-voice" && c.args.content === "语音房发言")).toBe(true);
  expect(session.messages["A-voice"]?.some((m) => m.id === "v1")).toBe(true);

  push("A-voice", "v2", 300);
  expect(session.messages["A-voice"]?.some((m) => m.id === "v2")).toBe(true);
  expect(canEdit("A-voice", session.messages["A-voice"]!.find((m) => m.id === "v1")!)).toBe(true);
  expect(canReact("A-voice")).toBe(true);

  await selectGuild("B");
  await selectGuild("A");
  expect(ui.target).toEqual(unjoinedTarget);

  await vs.leaveVoice();
  expect(ui.target).toEqual(unjoinedTarget);
  expect(sendBlock()).toBe("voice");
  expect(canSend()).toBe(false);
  expect(canEdit("A-voice", session.messages["A-voice"]!.find((m) => m.id === "v1")!)).toBe(false);
  expect(canReact("A-voice")).toBe(false);

  calls.length = 0;
  await loadHistory("A-voice");
  await loadOlder("A-voice");
  onGatewayStatus({ state: "ready", kind: "rebuilt" });
  for (let i = 0; i < 4; i++) await flush();
  readCurrent();
  expect(calls.some((c) => c.cmd === "messages" && c.args.channelId === "A-voice")).toBe(false);
  expect(calls.some((c) => c.cmd === "mark_read" && c.args.channelId === "A-voice")).toBe(false);
  expect(session.error).toBeNull();
  expect(session.recovery).not.toBe("partial");

  auto.channels = () => [raw("A-voice", "语音频道", 2), raw("A-t1", "综合", 1)];
  await reloadChannels("A");
  await selectGuild("A");
  expect(ui.target).toEqual({ kind: "channel", guildId: "A", channelId: "A-t1" });
  auto.channels = () => [raw("A-voice", "语音频道", 2), withOw("A-t1", "综合", [{ roleId: 0, allow: 0, deny: VIEW }])];
  await reloadChannels("A");
  expect(ui.target).toEqual({ kind: "none" });
});
