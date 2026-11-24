import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  auto,
  calls,
  flush,
  hold,
  installSessionMocks,
  m,
  pending,
  pg,
  release,
  resetKookSession,
} from "./helpers/sessionFixture";

installSessionMocks();

const {
  session, setSession, selectGuild, selectChannel, logout, enter,
  loadHistory, onGatewayStatus, onEvent, reconnectNow, guildUnread, readCurrent,
} = await import("../session");
const { setUi } = await import("../ui");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const ids = (c: string) => session.messages[c].map((x) => x.id);
const ready = (kind: "new" | "resumed" | "rebuilt") => onGatewayStatus({ state: "ready", kind });
const down = () => onGatewayStatus({ state: "disconnected", reason: "x", retry_in_ms: 1000 });
const push = (channelId: string, msgId: string, at = 99) =>
  onEvent({ type: "CHANNEL_MSG", channelType: "GROUP", toUserId: channelId, msgId, msgTimestamp: at, fromUserId: "u", content: JSON.stringify({ content: msgId }), extra: { author: { id: "u" } } });
const activations = () => calls.filter((c) => c.cmd === "activate_guild").map((c) => c.args.guildId);
const fetchesOf = (from: number) => calls.slice(from).filter((c) => c.cmd === "messages").map((c) => c.args.channelId);
const sys = (type: string, body: unknown) => onEvent({ type: "SYS_MSG", content: JSON.stringify({ type, body }) });
const pushFrom = (channelId: string, msgId: string, author: string, at = 99, guild = "A") =>
  onEvent({ type: "CHANNEL_MSG", channelType: "GROUP", toUserId: channelId, msgId, msgTimestamp: at, fromUserId: author,
    content: JSON.stringify({ content: msgId, extra: JSON.stringify({ type: 9, guild_id: guild, author: { id: author }, mention: [] }) }) });
const marks = () => calls.filter((c) => c.cmd === "mark_read");

test("续传成功不重新激活也不补拉，状态回到在线", async () => {
  ready("new");
  await selectGuild("A");
  down();
  expect(session.gateway).toBe("reconnecting");
  const n = calls.length;
  ready("resumed");
  expect(session.gateway).toBe("online");
  expect(session.recovery).toBe("resumed");
  expect(calls.slice(n).filter((c) => c.cmd !== "client_log")).toEqual([]);
});

test("续传失败重建后：重新激活所有进入过的服务器，补拉全部已缓存频道且当前频道优先", async () => {
  ready("new");
  await selectGuild("A");
  await selectChannel("A-t2");
  await selectGuild("B");
  expect(activations()).toEqual(["A", "B"]);
  auto.messages = ({ channelId, before }) => (before ? pg([]) : pg([m(`${channelId}-new`, 500)], false));
  const n = calls.length;
  down();
  ready("rebuilt");
  expect(session.gateway).toBe("syncing");
  await flush();
  await flush();
  expect(activations().slice(2).sort()).toEqual(["A", "B"]);
  const order = fetchesOf(n);
  expect(order[0]).toBe("B-t1");
  expect(new Set(order)).toEqual(new Set(["A-t1", "A-t2", "B-t1"]));
  expect(session.gateway).toBe("online");
  expect(session.recovery).toBe("rebuilt");
  expect(ids("A-t2")).toContain("A-t2-new");
});

test("补偿时单个频道失败不影响其余频道，结果为部分失败", async () => {
  ready("new");
  await selectGuild("A");
  await selectChannel("A-t2");
  auto.messages = ({ channelId }) => {
    if (channelId === "A-t1") throw { kind: "not_sent", message: "net" };
    return pg([m(`${channelId}-new`, 500)], false);
  };
  ready("rebuilt");
  for (let i = 0; i < 5; i++) await flush();
  expect(ids("A-t2")).toContain("A-t2-new");
  expect(session.recovery).toBe("partial");
  expect(session.gateway).toBe("online");
});

test("补偿期间再次断线则停止补偿，不误报已同步", async () => {
  ready("new");
  await selectGuild("A");
  await selectChannel("A-t2");
  hold.add("messages");
  ready("rebuilt");
  await flush();
  down();
  release("messages", pg([]));
  for (let i = 0; i < 5; i++) await flush();
  expect(session.gateway).toBe("reconnecting");
  expect(pending.filter((p) => p.cmd === "messages").length).toBe(0);
});

test("补偿期间退出登录，迟到结果不写回", async () => {
  ready("new");
  await selectGuild("A");
  hold.add("messages");
  ready("rebuilt");
  await flush();
  await logout();
  release("messages", pg([m("late", 1)]));
  await flush();
  expect(session.messages).toEqual({});
  expect(session.gateway).toBe("offline");
});

test("重复下发的消息不重复显示，也不重复计未读", async () => {
  await selectGuild("A");
  push("A-t1", "x");
  push("A-t1", "x");
  expect(ids("A-t1").filter((i) => i === "x").length).toBe(1);
  push("A-t2", "y");
  push("A-t2", "y");
  expect(session.unread["A-t2"]?.unread).toBe(true);
});

test("首次就绪激活就绪前已进入的服务器；仅在等待重连时可立即重连", async () => {
  await selectGuild("A");
  expect(activations()).toEqual([]);
  ready("new");
  await flush();
  expect(activations()).toEqual(["A"]);
  reconnectNow();
  expect(calls.some((c) => c.cmd === "gateway_reconnect")).toBe(false);
  down();
  reconnectNow();
  expect(calls.some((c) => c.cmd === "gateway_reconnect")).toBe(true);
});

test("首个会话补拉就绪前已打开的全部频道，不显示恢复提示", async () => {
  await selectGuild("A");
  await selectChannel("A-t2");
  const n = calls.length;
  ready("new");
  for (let i = 0; i < 5; i++) await flush();
  expect(new Set(fetchesOf(n))).toEqual(new Set(["A-t1", "A-t2"]));
  expect(session.gateway).toBe("online");
  expect(session.recovery).toBe(null);
});

test("补偿被断线打断后，即使续传成功也重新补偿", async () => {
  ready("new");
  await selectGuild("A");
  await selectChannel("A-t2");
  for (let i = 0; i < 5; i++) await flush();
  hold.add("messages");
  ready("rebuilt");
  await flush();
  down();
  release("messages", pg([]));
  hold.clear();
  const n = calls.length;
  ready("resumed");
  for (let i = 0; i < 5; i++) await flush();
  expect(new Set(fetchesOf(n))).toEqual(new Set(["A-t1", "A-t2"]));
  expect(session.recovery).toBe("rebuilt");
});

test("服务器重新激活失败计为部分失败", async () => {
  ready("new");
  await selectGuild("A");
  for (let i = 0; i < 5; i++) await flush();
  auto.activate_guild = () => { throw { kind: "not_sent", message: "net" }; };
  ready("rebuilt");
  for (let i = 0; i < 5; i++) await flush();
  expect(session.recovery).toBe("partial");
});

test("断档重建列表时保留拉取期间到达的实时消息", async () => {
  auto.messages = () => pg([m("a", 10)], false);
  await selectGuild("A");
  hold.add("messages");
  const p = loadHistory("A-t1");
  await flush();
  push("A-t1", "live", 5000);
  hold.clear();
  let k = 1000;
  auto.messages = () => pg([m(`n${k}`, k--)], false);
  release("messages", pg([m(`n${k}`, k--)], false));
  await p;
  expect(ids("A-t1")).toContain("live");
  expect(ids("A-t1")).not.toContain("a");
});

test("登录后拉取全部服务器未读，未进入过的服务器也有汇总", async () => {
  await logout();
  auto.me = () => ({ id: "me", username: "me" });
  auto.guilds = () => [{ id: "A", name: "A" }, { id: "B", name: "B" }];
  auto.unread = () => [
    { guildId: "B", channelId: "B-t1", unread: true, mentions: 0, readAt: 1 },
    { guildId: "B", channelId: "B-t2", unread: true, mentions: 2, readAt: 1 },
  ];
  await enter();
  expect(guildUnread("B")).toEqual({ unread: true, mentions: 2 });
  expect(guildUnread("A")).toEqual({ unread: false, mentions: 0 });
});

test("后台频道收到消息记未读；提及数取自 unread_count_changed；extra 为 JSON 字符串时可解析", async () => {
  await selectGuild("A");
  pushFrom("A-t2", "p1", "u");
  expect(session.unread["A-t2"]).toMatchObject({ guildId: "A", unread: true, mentions: 0 });
  sys("unread_count_changed", { type: 2, guild_id: "A", channel_id: "A-t2", mention_count: 1, msg_time: 100 });
  expect(session.unread["A-t2"].mentions).toBe(1);
});

test("本账号其他设备发送的消息不计未读", async () => {
  await selectGuild("A");
  pushFrom("A-t2", "own", "me");
  expect(session.unread["A-t2"]).toBeUndefined();
});

test("未激活服务器的未读事件同样生效", async () => {
  sys("unread_count_changed", { type: 2, guild_id: "B", channel_id: "B-t9", message_count: 1, msg_time: 5 });
  expect(guildUnread("B").unread).toBe(true);
});

test("另一设备已读清除未读；已读时间早于最新消息则保留", async () => {
  await selectGuild("A");
  pushFrom("A-t2", "a1", "u", 100);
  pushFrom("A-t2", "a2", "u", 200);
  sys("mark_as_batchread", { channel: [{ guild_id: "A", channel_id: "A-t2", time: 150 }] });
  expect(session.unread["A-t2"]?.unread).toBe(true);
  sys("mark_as_batchread", { channel: [{ guild_id: "A", channel_id: "A-t2", time: 200 }] });
  expect(session.unread["A-t2"]).toBeUndefined();
});

test("切到频道阅读后标记已读，成功后才清除；失败保留未读", async () => {
  await selectGuild("A");
  pushFrom("A-t2", "b1", "u", 100);
  auto.messages = () => pg([m("b1", 100, "u")]);
  auto.mark_read = () => { throw { kind: "not_sent", message: "net" }; };
  await selectChannel("A-t2");
  await flush();
  expect(marks().slice(-1)[0]?.args).toMatchObject({ channelId: "A-t2", msgId: "b1", time: 100 });
  expect(session.unread["A-t2"]?.unread).toBe(true);
  auto.mark_read = () => ({});
  readCurrent();
  await flush();
  expect(session.unread["A-t2"]).toBeUndefined();
});

test("阅读旧消息（不在底部）时不标记已读，回到底部后标记", async () => {
  await selectGuild("A");
  setUi("atBottom", false);
  auto.messages = () => pg([m("c1", 100, "u")]);
  pushFrom("A-t2", "c1", "u", 100);
  await selectChannel("A-t2");
  expect(marks().length).toBe(0);
  setUi("atBottom", true);
  readCurrent();
  await flush();
  expect(marks().length).toBe(1);
  expect(session.unread["A-t2"]).toBeUndefined();
});

test("当前频道正在阅读时收到消息直接标记已读", async () => {
  await selectGuild("A");
  pushFrom("A-t1", "d1", "u", 300);
  await flush();
  expect(marks().slice(-1)[0]?.args).toMatchObject({ channelId: "A-t1", msgId: "d1" });
  expect(session.unread["A-t1"]).toBeUndefined();
});

test("新会话补偿重新拉取未读；拉取期间到达的未读不被旧快照覆盖", async () => {
  ready("new");
  await selectGuild("A");
  await flush();
  hold.add("unread");
  ready("rebuilt");
  for (let i = 0; i < 5; i++) await flush();
  pushFrom("A-t2", "e1", "u", 400);
  release("unread", [{ guildId: "B", channelId: "B-t1", unread: true, mentions: 1, readAt: 0 }]);
  for (let i = 0; i < 5; i++) await flush();
  expect(session.unread["A-t2"]?.unread).toBe(true);
  expect(session.unread["B-t1"]?.mentions).toBe(1);
  expect(session.gateway).toBe("online");
});

test("未读拉取失败保留本地未读并计为部分失败", async () => {
  ready("new");
  await selectGuild("A");
  pushFrom("A-t2", "f1", "u", 500);
  auto.unread = () => { throw { kind: "not_sent", message: "net" }; };
  ready("rebuilt");
  for (let i = 0; i < 8; i++) await flush();
  expect(session.unread["A-t2"]?.unread).toBe(true);
  expect(session.recovery).toBe("partial");
});

test("重复下发的提及事件只计一次", async () => {
  await selectGuild("A");
  const ev = { type: 2, guild_id: "A", channel_id: "A-t2", mention_count: 1, msg_time: 700 };
  sys("unread_count_changed", ev);
  sys("unread_count_changed", ev);
  expect(session.unread["A-t2"].mentions).toBe(1);
});

test("已读后迟到的旧未读事件不恢复未读", async () => {
  await selectGuild("A");
  const ev = { type: 2, guild_id: "A", channel_id: "A-t2", message_count: 1, msg_time: 800 };
  sys("unread_count_changed", ev);
  sys("mark_as_batchread", { channel: [{ guild_id: "A", channel_id: "A-t2", time: 800 }] });
  expect(session.unread["A-t2"]).toBeUndefined();
  sys("unread_count_changed", ev);
  expect(session.unread["A-t2"]).toBeUndefined();
});

test("阅读中收到消息但标记已读失败，离开后仍显示未读与提及", async () => {
  await selectGuild("A");
  auto.mark_read = () => { throw { kind: "not_sent", message: "net" }; };
  pushFrom("A-t1", "g1", "u", 900);
  sys("unread_count_changed", { type: 2, guild_id: "A", channel_id: "A-t1", mention_count: 1, msg_time: 900 });
  await flush();
  await selectChannel("A-t2");
  expect(session.unread["A-t1"]).toMatchObject({ unread: true, mentions: 1 });
});
