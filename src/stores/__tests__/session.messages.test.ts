import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  auto,
  calls,
  flush,
  hist,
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
  session, setSession, selectGuild, selectChannel, send, logout,
  loadOlder, loadHistory, onEvent, jumpTo, loadNewer, jumpLatest, plainContent, editMessage,
} = await import("../session");
const { ui } = await import("../ui");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const ids = (c: string) => session.messages[c].map((x) => x.id);
const listIds = (ch: string) => (session.messages[ch] ?? []).map((m) => m.id);
const push = (channelId: string, msgId: string, at = 99) =>
  onEvent({ type: "CHANNEL_MSG", channelType: "GROUP", toUserId: channelId, msgId, msgTimestamp: at, fromUserId: "u", content: JSON.stringify({ content: msgId }), extra: { author: { id: "u" } } });
const sys = (type: string, body: unknown) => onEvent({ type: "SYS_MSG", content: JSON.stringify({ type, body }) });

test("旧账号的历史消息不写入新账号", async () => {
  await selectGuild("A");
  hold.add("messages");
  const p = selectChannel("A-t2");
  await logout();
  setSession({ phase: "ready", me: { id: "other", name: "o", online: true } });
  release("messages", pg([{ id: "old", author: { id: "x" }, content: "c" }]));
  await p;
  expect(session.messages["A-t2"]).toBeUndefined();
});

test("拉取历史期间发出的消息不被覆盖", async () => {
  await selectGuild("A");
  hold.add("messages");
  const p = selectChannel("A-t2");
  await flush();
  auto.send_message = () => ({ msg_id: "s1", msg_timestamp: 1 });
  expect(send({ kind: "channel", guildId: "A", channelId: "A-t2" }, "hi")).toBe(true);
  await flush();
  release("messages", pg([{ id: "h1", author: { id: "x" }, content: "c", create_at: 0 }]));
  await p;
  expect(session.messages["A-t2"].map((m) => m.id)).toEqual(["h1", "s1"]);
});

test("历史消息以 rong_id 为标识，与发送响应和推送一致", async () => {
  await selectGuild("A");
  auto.messages = () => pg([{ id: "internal24", rong_id: "uuid-1", author: { id: "x" }, content: "c", create_at: 1 }]);
  await selectChannel("A-t2");
  expect(session.messages["A-t2"].map((m) => m.id)).toEqual(["uuid-1"]);
});

test("上翻以最早消息为游标，前插去重且不覆盖期间的新消息", async () => {
  auto.messages = () => pg([m("c", 30), m("d", 40)], false);
  await selectGuild("A");
  expect(ids("A-t1")).toEqual(["c", "d"]);
  expect(session.history["A-t1"]).toEqual({ end: false, loading: false, failed: false });
  hold.add("messages");
  const p = loadOlder("A-t1");
  expect(session.history["A-t1"].loading).toBe(true);
  expect(calls[calls.length - 1].args).toEqual({ channelId: "A-t1", before: "c" });
  setSession("messages", "A-t1", (l) => [...l, { ...l[1], id: "e", createAt: 50 }]);
  release("messages", pg([m("a", 10), m("b", 20), m("c", 30)], false));
  await p;
  expect(ids("A-t1")).toEqual(["a", "b", "c", "d", "e"]);
  expect(session.history["A-t1"].end).toBe(false);
});

test("历史结束后不再请求；空历史直接为结束", async () => {
  auto.messages = () => pg([m("c", 30)], true);
  await selectGuild("A");
  expect(session.history["A-t1"].end).toBe(true);
  const n = calls.length;
  await loadOlder("A-t1");
  expect(calls.length).toBe(n);
  auto.messages = () => pg([], true);
  await selectChannel("A-t2");
  expect(session.messages["A-t2"]).toEqual([]);
  expect(session.history["A-t2"].end).toBe(true);
});

test("上翻失败可重试，期间不重复请求", async () => {
  auto.messages = () => pg([m("c", 30)], false);
  await selectGuild("A");
  auto.messages = () => Promise.reject({ kind: "not_sent", message: "网络错误" });
  await loadOlder("A-t1");
  expect(session.history["A-t1"]).toEqual({ end: false, loading: false, failed: true });
  expect(ids("A-t1")).toEqual(["c"]);
  hold.add("messages");
  const p = loadOlder("A-t1");
  const n = calls.length;
  void loadOlder("A-t1");
  expect(calls.length).toBe(n);
  release("messages", pg([m("b", 20)], true));
  await p;
  expect(ids("A-t1")).toEqual(["b", "c"]);
  expect(session.history["A-t1"]).toEqual({ end: true, loading: false, failed: false });
});

test("首次历史加载失败标记 failed，重试后恢复", async () => {
  auto.messages = () => Promise.reject({ kind: "not_sent", message: "网络错误" });
  await selectGuild("A");
  expect(session.history["A-t1"].failed).toBe(true);
  expect(session.messages["A-t1"]).toBeUndefined();
  auto.messages = () => pg([m("c", 30)]);
  await loadHistory("A-t1");
  expect(ids("A-t1")).toEqual(["c"]);
  expect(session.history["A-t1"].failed).toBe(false);
});

test("退出登录后迟到的上翻结果被丢弃", async () => {
  auto.messages = () => pg([m("c", 30)], false);
  await selectGuild("A");
  hold.add("messages");
  const p = loadOlder("A-t1");
  await logout();
  release("messages", pg([m("b", 20)]));
  await p;
  expect(session.messages["A-t1"]).toBeUndefined();
  expect(session.history["A-t1"]).toBeUndefined();
});

test("补拉最新页不清除进行中的上翻状态，不产生重复上翻", async () => {
  auto.messages = () => pg([m("b", 20), m("c", 30)], false);
  await selectGuild("A");
  hold.add("messages");
  const older = loadOlder("A-t1");
  const latest = loadHistory("A-t1");
  expect(session.history["A-t1"].loading).toBe(true);
  const n = calls.length;
  void loadOlder("A-t1");
  expect(calls.length).toBe(n);
  release("messages", pg([m("c", 30), m("d", 40)], false), (a) => !a.before);
  await latest;
  expect(session.history["A-t1"].loading).toBe(true);
  release("messages", pg([m("a", 10)], true));
  await older;
  expect(ids("A-t1")).toEqual(["a", "b", "c", "d"]);
});

test("断线期间超过一页的新消息：向前补齐到衔接处，不留缺口", async () => {
  auto.messages = () => pg([m("a", 10), m("b", 20)], false);
  await selectGuild("A");
  const pages: Record<string, unknown> = { "": pg([m("e", 50), m("f", 60)], false), e: pg([m("c", 30), m("d", 40)], false), c: pg([m("a", 10), m("b", 20)], false) };
  auto.messages = ({ before }) => pages[before ?? ""];
  await loadHistory("A-t1");
  expect(ids("A-t1")).toEqual(["a", "b", "c", "d", "e", "f"]);
});

test("断档超过上限时以最新页重建列表，上翻可继续", async () => {
  auto.messages = () => pg([m("a", 10)], false);
  await selectGuild("A");
  let k = 1000;
  auto.messages = () => pg([m(`n${k}`, k--)], false);
  await loadHistory("A-t1");
  expect(session.messages["A-t1"].some((x) => x.id === "a")).toBe(false);
  expect(session.history["A-t1"].end).toBe(false);
});

test("首次加载未返回时重复进入频道，不丢失暂存的实时消息", async () => {
  hold.add("messages");
  const p1 = loadHistory("A-t1");
  setSession("guilds", 0, { loaded: true, groups: [{ id: "g", name: "", channels: [{ id: "A-t1", name: "t", type: "text" }] }] });
  const p2 = loadHistory("A-t1");
  expect(pending.filter((x) => x.cmd === "messages").length).toBe(1);
  release("messages", pg([m("a", 10)]));
  await Promise.all([p1, p2]);
  expect(ids("A-t1")).toEqual(["a"]);
});

test("已有列表时重新拉取最新页只合并，保留已加载的更早消息与结束状态", async () => {
  auto.messages = () => pg([m("b", 20), m("c", 30)], false);
  await selectGuild("A");
  auto.messages = () => pg([m("a", 10)], true);
  await loadOlder("A-t1");
  auto.messages = () => pg([m("c", 30), m("d", 40)], false);
  await loadHistory("A-t1");
  expect(ids("A-t1")).toEqual(["a", "b", "c", "d"]);
  expect(session.history["A-t1"].end).toBe(true);
});

test("引用保留被引用消息 ID；历史、网关与本地回显一致，网关引用内容同样解析", async () => {
  auto.messages = () => pg([hist("m1", 10, { quote: { id: "i-q", rong_id: "q", type: 9, content: "(met)u2(met) hi", author: { id: "u2", username: "小明" } } })]);
  await selectGuild("A");
  expect(session.messages["A-t1"][0].quote).toMatchObject({ id: "q", authorId: "u2", author: "小明", text: "@小明 hi" });
  onEvent({ type: "CHANNEL_MSG", channelType: "GROUP", toUserId: "A-t1", msgId: "g1", msgTimestamp: 20, fromUserId: "u",
    content: JSON.stringify({ content: "x", extra: JSON.stringify({ type: 9, author: { id: "u" }, quote: { rong_id: "q", type: 9, content: "(met)u2(met)", author: { id: "u2", username: "小明" } } }) }) });
  expect(session.messages["A-t1"].find((m) => m.id === "g1")!.quote).toMatchObject({ id: "q", text: "@小明" });
  auto.send_message = () => ({ msg_id: "s1", msg_timestamp: 30 });
  send(ui.target, "re", { id: "g1", authorId: "u", author: "U", type: 9, content: "x", text: "x" });
  await flush();
  expect(session.messages["A-t1"].find((m) => m.id === "s1")!.quote).toMatchObject({ id: "g1", authorId: "u" });
});

test("同名用户按 ID 解析，未知类型给出可读说明", () => {
  setSession("users", { a: { id: "a", name: "同名", online: true }, b: { id: "b", name: "同名", online: true } });
  expect(plainContent(9, "(met)a(met)(met)zz(met)")).toBe("@同名@未知用户");
  expect(plainContent(2, "https://x")).toBe("[图片]");
  expect(plainContent(4, "u", { name: "a.zip", url: null, size: 1 })).toBe("[文件] a.zip");
  expect(plainContent(77, "")).toBe("[不支持的消息类型 77]");
  expect(plainContent(10, JSON.stringify([{ type: "card", modules: [{ type: "header", text: { type: "plain-text", content: "标题" } }] }]))).toBe("[卡片消息] 标题");
  expect(plainContent(10, "{坏")).toBe("[卡片消息]");
});

test("跳转：已加载的消息直接定位，不发请求", async () => {
  auto.messages = () => pg([hist("m1", 10), hist("m2", 20)]);
  await selectGuild("A");
  calls.length = 0;
  expect(await jumpTo("A-t1", "m1")).toBe("shown");
  expect(session.focus).toMatchObject({ channelId: "A-t1", id: "m1" });
  expect(calls.length).toBe(0);
});

test("跳转：消息已删除或无权限给出明确提示并标记引用", async () => {
  auto.messages = () => pg([hist("m1", 10, { quote: { rong_id: "q", type: 9, content: "x", author: { id: "u" } } })]);
  await selectGuild("A");
  auto.locate_message = () => null;
  expect(await jumpTo("A-t1", "q")).toBe("gone");
  expect(session.error).toContain("已被删除");
  expect(session.messages["A-t1"][0].quote!.gone).toBe(true);
});

test("跳转：其他频道的消息不加载", async () => {
  await selectGuild("A");
  auto.locate_message = () => ({ id: "q", channelId: "B-t1", createAt: 1 });
  expect(await jumpTo("A-t1", "q")).toBe("elsewhere");
  expect(calls.some((c) => c.cmd === "messages_after")).toBe(false);
});

test("跳转：加载目标前后一页作为片段，实时消息暂存，加载到最新后合并", async () => {
  auto.messages = ({ before }) => (before ? pg([hist("t", 5), hist("p", 4)], false) : pg([hist("m9", 90)], false));
  await selectGuild("A");
  auto.locate_message = () => ({ id: "t", channelId: "A-t1", createAt: 5 });
  auto.messages_after = ({ after }) => (after === "t" ? pg([hist("n1", 6)], false) : pg([hist("n2", 7)], true));
  expect(await jumpTo("A-t1", "t")).toBe("shown");
  expect(listIds("A-t1")).toEqual(["p", "t", "n1"]);
  expect(session.history["A-t1"].newer).toBe(true);
  expect(calls.find((c) => c.cmd === "messages" && c.args.before)!.args.before).toBe("n1");
  onEvent({ type: "CHANNEL_MSG", channelType: "GROUP", toUserId: "A-t1", msgId: "live", msgTimestamp: 100, fromUserId: "u", content: JSON.stringify({ content: "l", extra: { author: { id: "u" } } }) });
  expect(listIds("A-t1")).not.toContain("live");
  expect(calls.some((c) => c.cmd === "mark_read")).toBe(false);
  await loadNewer("A-t1");
  expect(listIds("A-t1")).toEqual(["p", "t", "n1", "n2", "live"]);
  expect(session.history["A-t1"].newer).toBe(false);
});

test("跳转：目标与已加载列表衔接时直接合并", async () => {
  auto.messages = ({ before }) => (before ? pg([hist("t", 5)], true) : pg([hist("n1", 6), hist("m9", 90)], false));
  await selectGuild("A");
  auto.locate_message = () => ({ id: "t", channelId: "A-t1", createAt: 5 });
  auto.messages_after = () => pg([hist("n1", 6)], false);
  expect(await jumpTo("A-t1", "t")).toBe("shown");
  expect(listIds("A-t1")).toEqual(["t", "n1", "m9"]);
  expect(session.history["A-t1"]).toMatchObject({ newer: false, end: true });
});

test("跳转：切换频道或再次跳转后，迟到结果不修改列表", async () => {
  auto.messages = () => pg([hist("m9", 90)], false);
  await selectGuild("A");
  hold.add("locate_message");
  const p = jumpTo("A-t1", "t");
  await selectChannel("A-t2");
  release("locate_message", { id: "t", channelId: "A-t1", createAt: 5 });
  expect(await p).toBe("stale");
  expect(listIds("A-t1")).toEqual(["m9"]);
  await selectChannel("A-t1");
  const first = jumpTo("A-t1", "t");
  const second = jumpTo("A-t1", "t2");
  release("locate_message", null, (a) => a.msgId === "t");
  expect(await first).toBe("stale");
  release("locate_message", null, (a) => a.msgId === "t2");
  expect(await second).toBe("gone");
});

test("跳转：再次点击已加载的引用，使进行中的跳转失效", async () => {
  auto.messages = () => pg([hist("m1", 10), hist("m9", 90)], false);
  await selectGuild("A");
  hold.add("locate_message");
  const first = jumpTo("A-t1", "t");
  expect(await jumpTo("A-t1", "m1")).toBe("shown");
  release("locate_message", { id: "t", channelId: "A-t1", createAt: 5 });
  expect(await first).toBe("stale");
  expect(listIds("A-t1")).toEqual(["m1", "m9"]);
  expect(session.focus).toMatchObject({ id: "m1" });
  expect(session.history["A-t1"].newer).toBeFalsy();
});

test("跳转替换列表后，替换前发出的上翻结果作废", async () => {
  auto.messages = () => pg([hist("m9", 90)], false);
  await selectGuild("A");
  hold.add("messages");
  const older = loadOlder("A-t1");
  auto.locate_message = () => ({ id: "t", channelId: "A-t1", createAt: 5 });
  auto.messages_after = () => pg([hist("n1", 6)], false);
  const j = jumpTo("A-t1", "t");
  await flush();
  release("messages", pg([hist("t", 5)], false), (a) => a.before === "n1");
  expect(await j).toBe("shown");
  release("messages", pg([hist("m8", 80)], false), (a) => a.before === "m9");
  await older;
  expect(listIds("A-t1")).toEqual(["t", "n1"]);
  expect(session.history["A-t1"]).toMatchObject({ loading: false, failed: false });
  hold.clear();
  auto.messages = () => pg([hist("m9", 90)], false);
  await jumpLatest("A-t1");
  expect(listIds("A-t1")).toEqual(["m9"]);
});

test("跳转：在片段中再跳到最新消息附近时替换片段，不拼接不连续的区间", async () => {
  auto.messages = ({ before }) => (before === "n1" ? pg([hist("p", 4), hist("t", 5)], false) : before ? pg([], true) : pg([hist("z", 200), hist("y", 201)], false));
  await selectGuild("A");
  auto.locate_message = ({ msgId }) => ({ id: msgId, channelId: "A-t1", createAt: 1 });
  auto.messages_after = ({ after }) => (after === "t" ? pg([hist("n1", 6)], false) : pg([], true));
  await jumpTo("A-t1", "t");
  expect(session.history["A-t1"].newer).toBe(true);
  auto.messages = () => pg([hist("x", 199), hist("w", 300)], false);
  expect(await jumpTo("A-t1", "w")).toBe("shown");
  expect(listIds("A-t1")).toEqual(["x", "w"]);
  expect(session.history["A-t1"].newer).toBe(false);
});

test("历史解析回应与编辑时间", async () => {
  auto.messages = () => pg([hist("x", 1, { updated_at: 99, reactions: [{ emoji: { id: "😂", name: "joy" }, count: 1, me: false }, { emoji: { id: "a", name: "a" }, count: 0, me: false }] })]);
  await selectGuild("A");
  const msg = session.messages["A-t1"].find((m) => m.id === "x")!;
  expect(msg.updatedAt).toBe(99);
  expect(msg.reactions!.map((r) => [r.id, r.count, r.me])).toEqual([["😂", 1, false]]);
});

test("历史消息带作者服务器昵称与系统标记", async () => {
  auto.messages = () => pg([{ id: "s1", rong_id: "s1", type: 9, content: "欢迎", create_at: 1, author: { id: "3900", username: "系统", is_sys: true } }, { id: "n1", rong_id: "n1", type: 9, content: "hi", create_at: 2, author: { id: "u9", username: "全局名", nickname: "服务器名" } }]);
  await selectGuild("A");
  const [s, n] = session.messages["A-t1"];
  expect(s.system).toBe(true);
  expect(n.system).toBeUndefined();
  expect(n.name).toBe("服务器名");
});

test("补偿删除已不存在的频道尾部消息并标记引用", async () => {
  auto.messages = () => pg([m("a", 10), m("b", 20), { ...m("c", 30), quote: { rong_id: "b", type: 1, content: "b" } }]);
  await selectGuild("A");
  auto.messages = () => pg([m("a", 10), { ...m("c", 30), quote: { rong_id: "b", type: 1, content: "b" } }]);
  await loadHistory("A-t1");
  expect(ids("A-t1")).toEqual(["a", "c"]);
  expect(session.messages["A-t1"][1].quote?.gone).toBe(true);
  auto.messages = () => pg([m("a", 10)]);
  await loadHistory("A-t1");
  expect(ids("A-t1")).toEqual(["a"]);
});

test("频道完整空历史清除旧消息并保留请求期间的消息", async () => {
  auto.messages = () => pg([m("a", 10), m("b", 20)]);
  await selectGuild("A");
  hold.add("messages");
  const pendingHistory = loadHistory("A-t1");
  push("A-t1", "live", 15);
  release("messages", pg([]));
  await pendingHistory;
  expect(ids("A-t1")).toEqual(["live"]);
});

test("补偿不清除请求期间编辑的消息且删除日志仍生效", async () => {
  auto.messages = () => pg([m("a", 10), m("b", 20), m("c", 30)]);
  await selectGuild("A");
  hold.add("messages");
  const pendingHistory = loadHistory("A-t1");
  sys("updated_message", { channel_id: "A-t1", rong_id: "b", content: "changed", updated_at: 40 });
  sys("deleted_message", { channel_id: "A-t1", rong_id: "c" });
  release("messages", pg([m("a", 10), m("c", 30)]));
  await pendingHistory;
  expect(ids("A-t1")).toEqual(["a", "b"]);
  expect(session.messages["A-t1"][1].content).toBe("changed");
});

test("频道补偿保留正在编辑但快照缺失的消息", async () => {
  auto.messages = () => pg([m("a", 10, "me"), m("b", 20)]);
  await selectGuild("A");
  hold.add("update_message");
  const editing = editMessage("A-t1", "a", "draft");
  auto.messages = () => pg([]);
  await loadHistory("A-t1");
  expect(ids("A-t1")).toEqual(["a"]);
  expect(session.messages["A-t1"][0]).toMatchObject({ content: "draft", pending: "editing" });
  release("update_message", null);
  await editing;
});

test("有限历史页保留最旧毫秒边界外未返回的消息", async () => {
  auto.messages = () => pg([m("boundary", 10), m("same-time", 10), m("gone", 20)], false);
  await selectGuild("A");
  auto.messages = () => pg([m("boundary", 10), m("new", 30)], false);
  await loadHistory("A-t1");
  expect(ids("A-t1")).toEqual(["boundary", "same-time", "new"]);
});
