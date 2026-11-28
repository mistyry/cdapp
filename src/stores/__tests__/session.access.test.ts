import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  VIEW,
  SEND,
  access,
  auto,
  calls,
  flush,
  hold,
  installSessionMocks,
  pending,
  pg,
  raw,
  release,
  resetKookSession,
  withOw,
} from "./helpers/sessionFixture";

installSessionMocks();

const {
  retryAccess, visible, session, setSession, selectGuild, selectChannel, send,
  canSend, logout, onGatewayStatus, onEvent, sendBlock, loadAccess, submit,
} = await import("../session");
const { ACCESS_TTL, refreshAccess } = await import("../session/access");
const { reloadChannels } = await import("../session/nav");
const { ui, setUi, currentKey } = await import("../ui");
const mv = await import("../mediaViewer");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const sys = (type: string, body: unknown) => onEvent({ type: "SYS_MSG", content: JSON.stringify({ type, body }) });
const sysTo = (target: string, type: string, body: any) =>
  onEvent({ type: "SYS_MSG", channelType: "GROUP", toUserId: target, msgId: `${type}-${Math.random()}`, content: JSON.stringify({ type, body }) });

test("隐藏无查看权限的频道，进入服务器跳过它", async () => {
  auto.channels = () => [withOw("A-hidden", "h", [{ roleId: 0, allow: 0, deny: VIEW }]), raw("A-t1", "t1")];
  await selectGuild("A");
  expect(ui.target).toMatchObject({ channelId: "A-t1" });
  await selectChannel("A-hidden");
  expect(ui.target).toMatchObject({ channelId: "A-t1" });
});

test("角色覆盖允许查看时可见", async () => {
  auto.guild_access = ({ guildId }) => access(guildId, { myRoles: [5], roles: [{ id: 5, name: "r", color: 0, position: 1, hoist: false, permissions: 0 }] });
  auto.channels = () => [withOw("A-priv", "p", [{ roleId: 0, allow: 0, deny: VIEW }, { roleId: 5, allow: VIEW, deny: 0 }])];
  await selectGuild("A");
  expect(ui.target).toMatchObject({ channelId: "A-priv" });
  expect(canSend()).toBe(true);
});

test("无发送权限时不能发送且给出原因", async () => {
  auto.channels = () => [withOw("A-ro", "ro", [{ roleId: 0, allow: 0, deny: SEND }])];
  await selectGuild("A");
  expect(ui.target).toMatchObject({ channelId: "A-ro" });
  expect(sendBlock()).toBe("denied");
  expect(send(ui.target, "hi")).toBe(false);
  expect(calls.some((c) => c.cmd === "send_message")).toBe(false);
});

test("权限依据加载中或失败时不视为已授权，重试后恢复", async () => {
  hold.add("guild_access");
  const p = selectGuild("A");
  await flush();
  expect(sendBlock({ kind: "channel", guildId: "A", channelId: "A-t1" })).toBe("loading");
  release("guild_access", Promise.reject("网络错误"));
  await p;
  expect(session.access.A.status).toBe("failed");
  expect(ui.target).toEqual({ kind: "none" });
  expect(sendBlock({ kind: "channel", guildId: "A", channelId: "A-t1" })).toBe("failed");
  expect(canSend()).toBe(false);
  expect(calls.some((c) => c.cmd === "messages")).toBe(false);
  hold.clear();
  await retryAccess("A");
  expect(ui.target).toMatchObject({ channelId: "A-t1" });
  expect(sendBlock()).toBeNull();
});

test("刷新权限失败保留已有依据", async () => {
  await selectGuild("A");
  auto.guild_access = () => Promise.reject("x");
  await loadAccess("A");
  expect(session.access.A.status).toBe("ready");
  expect(canSend()).toBe(true);
});

test("退出登录后迟到的权限结果被丢弃", async () => {
  hold.add("guild_access");
  const p = selectGuild("A");
  await flush();
  await logout();
  release("guild_access", access("A"));
  await p;
  expect(session.access).toEqual({});
});

test("频道覆盖变化后重新拉取频道列表", async () => {
  await selectGuild("A");
  auto.channels = () => [withOw("A-t1", "t1", [{ roleId: 0, allow: 0, deny: SEND }])];
  sysTo("A", "updated_channel", { id: "A-t1", guild_id: "A" });
  await flush();
  expect(sendBlock()).toBe("denied");
});

test("权限请求进行中收到角色变化：另发请求并采用新结果", async () => {
  await selectGuild("A");
  hold.add("guild_access");
  const first = loadAccess("A");
  sysTo("A", "user_role_change", { guild_id: "A", user_id: "me", roles: [] });
  await flush();
  expect(pending.filter((p) => p.cmd === "guild_access").length).toBe(2);
  release("guild_access", access("A", { everyone: VIEW }), () => true);
  release("guild_access", access("A", { everyone: VIEW | SEND }), () => true);
  await first;
  await flush();
  expect(sendBlock()).toBeNull();
});

test("当前频道失去查看权限后切到其他可见频道，全部不可见时清空会话", async () => {
  await selectGuild("A");
  expect(ui.target).toMatchObject({ channelId: "A-t1" });
  auto.channels = () => [withOw("A-t1", "t1", [{ roleId: 0, allow: 0, deny: VIEW }]), raw("A-t2", "t2")];
  sysTo("A", "updated_channel", { guild_id: "A" });
  await flush();
  await flush();
  expect(ui.target).toMatchObject({ channelId: "A-t2" });
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: 0 });
  sysTo("A", "updated_role", { role_id: 0 });
  await flush();
  await flush();
  expect(ui.target.kind).toBe("none");
});

test("补偿时权限刷新失败计为部分失败", async () => {
  await selectGuild("A");
  auto.guild_access = () => Promise.reject("x");
  onGatewayStatus({ state: "ready", kind: "rebuilt" });
  for (let i = 0; i < 5; i++) await flush();
  expect(session.recovery).toBe("partial");
  expect(session.access.A.status).toBe("ready");
});

test("权限依据加载中时不显示频道，避免暴露未过滤的名称", async () => {
  hold.add("guild_access");
  const p = selectGuild("A");
  await flush();
  await flush();
  const c = session.guilds[0].groups.flatMap((g) => g.channels)[0];
  expect(c).toBeDefined();
  expect(visible(c)).toBe(false);
  release("guild_access", access("A"));
  await p;
  expect(visible(c)).toBe(true);
});

test("无 SEND 的文字频道可阅读但不发送", async () => {
  auto.channels = () => [withOw("A-ro", "ro", [{ roleId: 0, allow: 0, deny: SEND }])];
  await selectGuild("A");
  expect(ui.target).toMatchObject({ channelId: "A-ro" });
  expect(calls.some((c) => c.cmd === "messages" && c.args.channelId === "A-ro")).toBe(true);
  expect(sendBlock()).toBe("denied");
  setUi("drafts", currentKey(), "hi");
  expect(canSend()).toBe(false);
  expect(submit(ui.target, "hi")).toBe(false);
  expect(calls.some((c) => c.cmd === "send_message")).toBe(false);
});

test("同步子频道不叠加父分组覆盖", async () => {
  auto.channels = () => [
    { ...raw("cat", "c", 0), overwrites: [{ roleId: 0, allow: 0, deny: VIEW }], userOverwrites: [] },
    { ...withOw("A-sync", "s", []), parentId: "cat", permissionSync: true },
  ];
  await selectGuild("A");
  expect(ui.target).toMatchObject({ channelId: "A-sync" });
  expect(session.guilds[0].groups[0].channels[0].sync).toBe(true);
});

test("权限撤销后移除内容、未读，切离当前频道并丢弃迟到历史", async () => {
  auto.channels = () => [raw("A-t1", "t1"), raw("A-t2", "t2"), raw("A-t3", "t3")];
  await selectGuild("A");
  await selectChannel("A-t2");
  setSession("unread", "A-t2", { guildId: "A", unread: true, mentions: 1, readAt: 0 });
  auto.channels = () => [raw("A-t1", "t1"), withOw("A-t2", "t2", [{ roleId: 0, allow: 0, deny: VIEW }]), raw("A-t3", "t3")];
  await reloadChannels("A");
  expect(session.messages["A-t2"]).toBeUndefined();
  expect(session.unread["A-t2"]).toBeUndefined();
  expect(ui.target).toMatchObject({ channelId: "A-t1" });
  sys("unread_count_changed", { channel_id: "A-t2", guild_id: "A", msg_time: 99, mention_count: 1 });
  expect(session.unread["A-t2"]).toBeUndefined();
  hold.add("messages");
  const late = selectChannel("A-t3");
  await flush();
  hold.delete("messages");
  auto.channels = () => [raw("A-t1", "t1"), withOw("A-t3", "t3", [{ roleId: 0, allow: 0, deny: VIEW }])];
  await reloadChannels("A");
  release("messages", pg([{ id: "m1", rong_id: "m1", content: "x", type: 1, author: { id: "u" }, create_at: 1 }]), (a) => a.channelId === "A-t3");
  await late;
  expect(session.messages["A-t3"]).toBeUndefined();
  expect(ui.target).toMatchObject({ channelId: "A-t1" });
});

test("updated_guild 合并刷新角色依据与频道覆盖", async () => {
  await selectGuild("A");
  calls.length = 0;
  for (let i = 0; i < 3; i++) sys("updated_guild", { id: "A", name: "A" });
  await new Promise((r) => setTimeout(r, 350));
  expect(calls.filter((c) => c.cmd === "guild_access").length).toBe(1);
  expect(calls.filter((c) => c.cmd === "channels").length).toBe(1);
});

test("撤销后迟到的频道消息推送不写回", async () => {
  auto.channels = () => [raw("A-t1", "t1"), raw("A-t2", "t2")];
  await selectGuild("A");
  await selectChannel("A-t2");
  auto.channels = () => [raw("A-t1", "t1"), withOw("A-t2", "t2", [{ roleId: 0, allow: 0, deny: VIEW }])];
  await reloadChannels("A");
  onEvent({ type: "CHANNEL_MSG", channelType: "GROUP", toUserId: "A-t2", msgId: "late1", msgTimestamp: 5, fromUserId: "u", content: JSON.stringify({ content: "x" }), extra: { author: { id: "u" } } });
  expect(session.messages["A-t2"]).toBeUndefined();
  expect(session.unread["A-t2"]).toBeUndefined();
});

test("窗口恢复的刷新复用在途请求并节流", async () => {
  await selectGuild("A");
  const now = Date.now;
  Date.now = () => now() + ACCESS_TTL + 1;
  try {
    calls.length = 0;
    hold.add("guild_access");
    const p1 = refreshAccess("A");
    const p2 = refreshAccess("A");
    expect(calls.filter((c) => c.cmd === "guild_access").length).toBe(1);
    release("guild_access", access("A"));
    await Promise.all([p1, p2]);
    hold.clear();
    await refreshAccess("A");
    expect(calls.filter((c) => c.cmd === "guild_access").length).toBe(1);
  } finally {
    Date.now = now;
  }
});

test("当前频道失去查看权限且无替代频道时关闭查看器并暂停活跃音频", async () => {
  auto.channels = () => [raw("A-only", "only")];
  await selectGuild("A");
  expect(ui.target).toMatchObject({ channelId: "A-only" });

  let paused = 0;
  mv.claimActiveAudio("a-hidden", () => { paused++; });
  mv.openViewer([{ kind: "image", src: "https://img.kookapp.cn/assets/x.png" }], 0);
  expect(mv.viewer.open).toBe(true);

  auto.channels = () => [withOw("A-only", "only", [{ roleId: 0, allow: 0, deny: VIEW }])];
  await reloadChannels("A");
  expect(ui.target).toEqual({ kind: "none" });
  expect(mv.viewer.open).toBe(false);
  expect(paused).toBe(1);
  expect(mv.activeAudioId()).toBeNull();
});

test("reloadChannels 与 loadAccess 仅清理目标服务器的隐藏频道数据，不影响其他服务器", async () => {
  auto.channels = ({ guildId }) =>
    guildId === "A"
      ? [raw("A-t1", "t1"), raw("A-t2", "t2")]
      : [raw("B-t1", "t1"), withOw("B-hide", "h", [{ roleId: 0, allow: 0, deny: VIEW }])];
  await selectGuild("A");
  await selectGuild("B");
  setSession("messages", "A-t2", [{ id: "m-a", author: "u", createAt: 1, time: "", short: "", type: 1, content: "a" }]);
  setSession("unread", "A-t2", { guildId: "A", unread: true, mentions: 1, readAt: 0 });
  setSession("messages", "B-hide", [{ id: "m-b", author: "u", createAt: 1, time: "", short: "", type: 1, content: "b" }]);
  setSession("unread", "B-hide", { guildId: "B", unread: true, mentions: 1, readAt: 0 });

  auto.channels = ({ guildId }) =>
    guildId === "A"
      ? [raw("A-t1", "t1"), withOw("A-t2", "t2", [{ roleId: 0, allow: 0, deny: VIEW }])]
      : [raw("B-t1", "t1"), withOw("B-hide", "h", [{ roleId: 0, allow: 0, deny: VIEW }])];
  await reloadChannels("A");

  expect(session.messages["A-t2"]).toBeUndefined();
  expect(session.unread["A-t2"]).toBeUndefined();
  expect(session.messages["B-hide"]).toBeDefined();
  expect(session.unread["B-hide"]).toBeDefined();
  expect(ui.target).toEqual({ kind: "channel", guildId: "B", channelId: "B-t1" });
});
