import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  CODE_A,
  CODE_B,
  auto,
  calls,
  chat,
  dmMsg,
  flush,
  hold,
  installSessionMocks,
  pg,
  pm,
  release,
  resetKookSession,
  setupDmA,
} from "./helpers/sessionFixture";

installSessionMocks();

const {
  session, setSession, selectGuild, selectChannel, openDm, canSend, logout, enter,
  onEvent, loadDms, selectDm, openDmWith, loadDmOlder, loadDmHistory, dmKey, dmUnreadTotal, readCurrent,
} = await import("../session");
const { ui, setUi, currentKey } = await import("../ui");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

test("私信入口加载会话列表，映射 chat_code 与用户 ID，翻页去重并保持降序", async () => {
  auto.dm_chats = ({ page }) => (page === 1
    ? { items: [chat(CODE_A, "u1", 30, 2, "hi"), chat(CODE_B, "u2", 20)], page: 1, pageTotal: 2, total: 3 }
    : { items: [chat(CODE_B, "u2", 20), chat("c".repeat(32), "u3", 10)], page: 2, pageTotal: 2, total: 3 });
  openDm();
  await flush();
  expect(ui.target).toEqual({ kind: "none" });
  expect(session.dms.map((c) => c.code)).toEqual([CODE_A, CODE_B]);
  expect(session.dmByUser).toEqual({ u1: CODE_A, u2: CODE_B });
  expect(dmUnreadTotal()).toBe(2);
  await loadDms(true);
  expect(session.dms.map((c) => c.target.id)).toEqual(["u1", "u2", "u3"]);
  expect(session.dmList.page).toBe(2);
  await loadDms(true);
  expect(calls.filter((c) => c.cmd === "dm_chats").length).toBe(2);
});

test("私信列表为空与失败状态", async () => {
  auto.dm_chats = () => ({ items: [], page: 1, pageTotal: 1, total: 0 });
  openDm();
  await flush();
  expect(session.dmList).toMatchObject({ loaded: true, failed: false });
  expect(session.dms).toEqual([]);
  await logout();
  setSession({ phase: "ready", me: { id: "me", name: "me", online: true } });
  auto.dm_chats = () => Promise.reject({ kind: "not_sent", message: "x" });
  openDm();
  await flush();
  expect(session.dmList).toMatchObject({ loaded: false, failed: true, loading: false });
});

test("私信历史以 chat_code 请求，存放在独立键下，不与同名频道 ID 混用", async () => {
  auto.dm_chats = () => ({ items: [chat(CODE_A, "u1", 30)], page: 1, pageTotal: 1, total: 1 });
  auto.dm_messages = ({ chatCode }) => (chatCode === CODE_A ? pg([dmMsg("d1", 1), dmMsg("d2", 2)], false) : pg([]));
  openDm();
  await flush();
  await selectDm(CODE_A);
  expect(ui.target).toEqual({ kind: "dm", chatId: CODE_A });
  expect(session.messages[dmKey(CODE_A)].map((m) => m.id)).toEqual(["d1", "d2"]);
  expect(session.messages[CODE_A]).toBeUndefined();
  expect(calls.some((c) => c.cmd === "messages")).toBe(false);
  auto.dm_messages = () => pg([dmMsg("d0", 0)]);
  await loadDmOlder(CODE_A);
  expect(calls.filter((c) => c.cmd === "dm_messages").pop()!.args).toEqual({ chatCode: CODE_A, before: "d1" });
  expect(session.messages[dmKey(CODE_A)].map((m) => m.id)).toEqual(["d0", "d1", "d2"]);
  expect(session.history[dmKey(CODE_A)].end).toBe(true);
});

test("上翻在途时最新页替换私信列表，迟到的旧页被丢弃，不形成空洞", async () => {
  auto.dm_chats = () => ({ items: [chat(CODE_A, "u1", 30)], page: 1, pageTotal: 1, total: 1 });
  auto.dm_messages = () => pg([dmMsg("d10", 10), dmMsg("d11", 11)], false);
  openDm();
  await flush();
  await selectDm(CODE_A);
  hold.add("dm_messages");
  const older = loadDmOlder(CODE_A);
  const refresh = loadDmHistory(CODE_A);
  release("dm_messages", pg([dmMsg("d50", 50), dmMsg("d51", 51)], false), (x) => !x.before);
  await refresh;
  expect(session.messages[dmKey(CODE_A)].map((m) => m.id)).toEqual(["d50", "d51"]);
  release("dm_messages", pg([dmMsg("d1", 1)], false), (x) => x.before === "d10");
  await older;
  expect(session.messages[dmKey(CODE_A)].map((m) => m.id)).toEqual(["d50", "d51"]);
  expect(session.history[dmKey(CODE_A)]).toMatchObject({ end: false, loading: false });
  hold.delete("dm_messages");
  auto.dm_messages = () => pg([dmMsg("d49", 49)], false);
  await loadDmOlder(CODE_A);
  expect(calls.filter((c) => c.cmd === "dm_messages").pop()!.args).toEqual({ chatCode: CODE_A, before: "d50" });
});

test("频道与多个私信快速切换，迟到的私信历史不改变当前会话，草稿与引用互不残留", async () => {
  await selectGuild("A");
  setUi("drafts", currentKey(), "频道草稿");
  setUi("replies", currentKey(), { id: "r", author: "x", text: "q" });
  hold.add("dm_messages");
  const a = selectDm(CODE_A);
  const b = selectDm(CODE_B);
  expect(currentKey()).toBe(`dm:${CODE_B}`);
  expect(ui.drafts[currentKey()]).toBeUndefined();
  expect(ui.replies[currentKey()]).toBeUndefined();
  setUi("drafts", currentKey(), "私信B草稿");
  release("dm_messages", pg([dmMsg("b1", 1)]), (x) => x.chatCode === CODE_B);
  await b;
  const back = selectChannel("A-t1");
  await back;
  release("dm_messages", pg([dmMsg("a1", 1)]), (x) => x.chatCode === CODE_A);
  await a;
  await flush();
  expect(ui.target).toMatchObject({ kind: "channel", channelId: "A-t1" });
  expect(ui.drafts["channel:A-t1"]).toBe("频道草稿");
  expect(ui.replies["channel:A-t1"]).toMatchObject({ id: "r" });
  expect(ui.drafts[`dm:${CODE_B}`]).toBe("私信B草稿");
  expect(session.messages[dmKey(CODE_A)].map((m) => m.id)).toEqual(["a1"]);
  expect(session.messages[dmKey(CODE_B)].map((m) => m.id)).toEqual(["b1"]);
  expect(session.messages["A-t1"].some((m) => m.id === "a1" || m.id === "b1")).toBe(false);
  expect(canSend({ kind: "dm", chatId: CODE_A })).toBe(false);
});

test("从成员打开私信：已知映射直接打开，未知时请求一次并合并并发调用", async () => {
  auto.dm_messages = () => pg([]);
  auto.open_dm = ({ userId }) => chat(CODE_B, userId, 5);
  hold.add("open_dm");
  const p1 = openDmWith("u2");
  const p2 = openDmWith("u2");
  release("open_dm", chat(CODE_B, "u2", 5));
  expect(await p1).toBe(CODE_B);
  expect(await p2).toBe(CODE_B);
  expect(calls.filter((c) => c.cmd === "open_dm").length).toBe(1);
  expect(ui.target).toEqual({ kind: "dm", chatId: CODE_B });
  expect(session.dmByUser.u2).toBe(CODE_B);
  hold.clear();
  await openDmWith("u2");
  expect(calls.filter((c) => c.cmd === "open_dm").length).toBe(1);
  expect(await openDmWith("me")).toBeNull();
});

test("打开私信期间切到频道则不跳转；退出登录后迟到结果不写入新会话", async () => {
  await selectGuild("A");
  hold.add("open_dm");
  const p = openDmWith("u9");
  await selectChannel("A-t2");
  release("open_dm", chat(CODE_A, "u9", 1));
  await p;
  expect(ui.target).toMatchObject({ kind: "channel", channelId: "A-t2" });
  expect(session.dmByUser.u9).toBe(CODE_A);

  hold.add("dm_chats");
  openDm();
  await logout();
  setSession({ phase: "ready", me: { id: "me", name: "me", online: true } });
  release("dm_chats", { items: [chat(CODE_A, "u1", 1, 3)], page: 1, pageTotal: 1, total: 1 });
  await flush();
  expect(session.dms).toEqual([]);
  expect(session.dmByUser).toEqual({});
});

test("私信推送按 extra.code 路由：追加历史、更新摘要排序与未读，重复推送不重复计数", async () => {
  auto.dm_chats = () => ({ items: [chat(CODE_A, "u1", 30), chat(CODE_B, "u2", 20)], page: 1, pageTotal: 1, total: 2 });
  auto.dm_messages = () => pg([dmMsg("b1", 20, "u2")]);
  openDm();
  await flush();
  await selectDm(CODE_B);
  await selectGuild("A");
  const ev = pm(CODE_B, "b2", 40, "u2");
  onEvent(ev);
  onEvent(ev);
  expect(session.dms.map((c) => c.code)).toEqual([CODE_B, CODE_A]);
  expect(session.dms[0]).toMatchObject({ unread: 1, preview: "b2", latestAt: 40 });
  expect(session.messages[dmKey(CODE_B)].map((m) => m.id)).toEqual(["b1", "b2"]);
  expect(session.messages["A-t1"].some((m) => m.id === "b2")).toBe(false);
  onEvent(pm(CODE_A, "a9", 50, "me"));
  expect(session.dms.find((c) => c.code === CODE_A)!.unread).toBe(0);
});

test("打开有未读的私信时按最后一条标记已读，成功后清零；失败保留", async () => {
  auto.dm_chats = () => ({ items: [chat(CODE_A, "u1", 2, 2)], page: 1, pageTotal: 1, total: 1 });
  auto.dm_messages = () => pg([dmMsg("d1", 1), dmMsg("d2", 2)]);
  auto.mark_dm_read = () => Promise.reject({ kind: "not_sent", message: "x" });
  openDm();
  await flush();
  await selectDm(CODE_A);
  await flush();
  expect(calls.find((c) => c.cmd === "mark_dm_read")!.args).toEqual({ chatCode: CODE_A, msgId: "d2", time: 2 });
  expect(session.dms[0].unread).toBe(2);
  auto.mark_dm_read = () => null;
  readCurrent();
  await flush();
  expect(session.dms[0].unread).toBe(0);
  const n = calls.filter((c) => c.cmd === "mark_dm_read").length;
  readCurrent();
  await flush();
  expect(calls.filter((c) => c.cmd === "mark_dm_read").length).toBe(n);
});

test("私信删除事件移除消息；跨端已读事件清零未读", async () => {
  auto.dm_chats = () => ({ items: [chat(CODE_A, "u1", 2, 1)], page: 1, pageTotal: 1, total: 1 });
  auto.dm_messages = () => pg([dmMsg("d1", 1), dmMsg("d2", 2)]);
  hold.add("mark_dm_read");
  openDm();
  await flush();
  await selectDm(CODE_A);
  await selectGuild("A");
  onEvent({ type: "SYS_MSG", content: JSON.stringify({ type: "private_message_deleted", body: { code: CODE_A, id: "9001", rong_id: "d2", author_id: 1 } }) });
  expect(session.messages[dmKey(CODE_A)].map((m) => m.id)).toEqual(["d1"]);
  onEvent({ type: "SYS_MSG", content: JSON.stringify({ type: "mark_as_batchread", body: { user_chat: [{ chat_code: CODE_A, time: 5 }, { channel_or_code: CODE_A, read_time: 5 }, { code: CODE_A, time: 5 }] } }) });
  expect(session.dms[0].unread).toBe(1);
  onEvent({ type: "SYS_MSG", content: JSON.stringify({ type: "mark_as_batchread", body: { user_chat: [{ code: CODE_A, last_read_time: 5, latest_msg_time: 5 }] } }) });
  expect(session.dms[0].unread).toBe(0);
  await flush();
  expect(session.dms[0].unread).toBe(0);
});

test("登录后即加载私信列表：未打开私信入口也显示未读，新会话推送刷新列表", async () => {
  await logout();
  auto.me = () => ({ id: "me", username: "me" });
  auto.guilds = () => [];
  auto.dm_chats = () => ({ items: [chat(CODE_A, "u1", 30, 2)], page: 1, pageTotal: 1, total: 1 });
  await enter();
  await flush();
  expect(dmUnreadTotal()).toBe(2);
  auto.dm_chats = () => ({ items: [chat(CODE_B, "u2", 40, 1), chat(CODE_A, "u1", 30, 2)], page: 1, pageTotal: 1, total: 2 });
  onEvent(pm(CODE_B, "b1", 40, "u2"));
  await flush();
  expect(session.dms.map((c) => c.code)).toEqual([CODE_B, CODE_A]);
  expect(dmUnreadTotal()).toBe(3);
});

test("列表尚未加载时收到私信也加载列表", async () => {
  auto.dm_chats = () => ({ items: [chat(CODE_A, "u1", 40, 1)], page: 1, pageTotal: 1, total: 1 });
  onEvent(pm(CODE_A, "a1", 40));
  await flush();
  expect(dmUnreadTotal()).toBe(1);
});

test("刷新私信列表移除服务端已不返回的会话", async () => {
  auto.dm_chats = () => ({ items: [chat(CODE_A, "u1", 30), chat(CODE_B, "u2", 20, 4)], page: 1, pageTotal: 1, total: 2 });
  openDm();
  await flush();
  expect(dmUnreadTotal()).toBe(4);
  auto.dm_chats = () => ({ items: [chat(CODE_A, "u1", 30)], page: 1, pageTotal: 1, total: 1 });
  await loadDms();
  expect(session.dms.map((c) => c.code)).toEqual([CODE_A]);
  expect(dmUnreadTotal()).toBe(0);
});

test("迟到的列表结果不回退请求期间推送更新的摘要、排序与未读", async () => {
  auto.dm_chats = () => ({ items: [chat(CODE_A, "u1", 30), chat(CODE_B, "u2", 20)], page: 1, pageTotal: 1, total: 2 });
  openDm();
  await flush();
  hold.add("dm_chats");
  const p = loadDms();
  onEvent(pm(CODE_B, "b2", 40, "u2"));
  release("dm_chats", { items: [chat(CODE_A, "u1", 30), chat(CODE_B, "u2", 20, 0, "old")], page: 1, pageTotal: 1, total: 2 });
  await p;
  expect(session.dms.map((c) => c.code)).toEqual([CODE_B, CODE_A]);
  expect(session.dms[0]).toMatchObject({ preview: "b2", latestAt: 40, unread: 1 });
});

test("退出登录清除私信标记中状态，重新登录后可再次标记已读", async () => {
  auto.dm_chats = () => ({ items: [chat(CODE_A, "u1", 2, 2)], page: 1, pageTotal: 1, total: 1 });
  auto.dm_messages = () => pg([dmMsg("d1", 1), dmMsg("d2", 2)]);
  hold.add("mark_dm_read");
  openDm();
  await flush();
  await selectDm(CODE_A);
  await flush();
  expect(calls.filter((c) => c.cmd === "mark_dm_read").length).toBe(1);
  await logout();
  release("mark_dm_read", null);
  await flush();
  hold.delete("mark_dm_read");
  auto.mark_dm_read = () => null;
  setSession({ phase: "ready", me: { id: "me", name: "me", online: true } });
  openDm();
  await flush();
  await selectDm(CODE_A);
  await flush();
  expect(calls.filter((c) => c.cmd === "mark_dm_read").length).toBe(2);
  expect(session.dms[0].unread).toBe(0);
});

test("移除的私信会话清理映射并可从成员重新打开", async () => {
  await setupDmA(openDm, selectDm);
  auto.dm_chats = () => ({ items: [], page: 1, pageTotal: 1, total: 0 });
  await loadDms();
  expect(session.dmByUser.u1).toBeUndefined();
  auto.open_dm = () => chat(CODE_A, "u1", 2);
  await openDmWith("u1");
  expect(calls.filter((c) => c.cmd === "open_dm")).toHaveLength(1);
  expect(canSend()).toBe(true);
});
