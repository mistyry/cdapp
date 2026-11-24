import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  VIEW,
  SEND,
  MANAGE,
  REACT,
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
  session, setSession, selectGuild, logout, loadHistory, onEvent,
  editMessage, deleteMessage, toggleReaction, isReacting, reactFailed, canEdit, canDelete, canReact,
} = await import("../session");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const sys = (type: string, body: unknown) => onEvent({ type: "SYS_MSG", content: JSON.stringify({ type, body }) });
const listIds = (ch: string) => (session.messages[ch] ?? []).map((m) => m.id);
const msgOf = (id: string) => session.messages["A-t1"].find((m) => m.id === id);

const setupMsgs = async (perm = VIEW | SEND | REACT) => {
  auto.guild_access = ({ guildId }) => ({ guildId, ownerId: "o", master: false, myRoles: [], roles: [{ id: 0, name: "@全体成员", color: 0, position: 999, hoist: false, permissions: perm }] });
  auto.messages = () => pg([
    hist("mine", 10, { author: { id: "me", username: "me" } }),
    hist("other", 20, { reactions: [{ emoji: { id: "👍", name: "thumbsup" }, count: 2, me: true }], updated_at: 0 }),
  ]);
  await selectGuild("A");
  await flush();
};

test("编辑与删除权限：仅本人消息可编辑；他人消息需管理消息权限；权限未知不授权", async () => {
  await setupMsgs();
  expect(canEdit("A-t1", msgOf("mine")!)).toBe(true);
  expect(canEdit("A-t1", msgOf("other")!)).toBe(false);
  expect(canDelete("A-t1", msgOf("mine")!)).toBe(true);
  expect(canDelete("A-t1", msgOf("other")!)).toBe(false);
  expect(canReact("A-t1")).toBe(true);
  await logout();
  setSession({ phase: "ready", me: { id: "me", name: "me", online: true }, guilds: [{ id: "A", name: "A", groups: [] }] });
  await setupMsgs(VIEW | SEND | MANAGE);
  expect(canDelete("A-t1", msgOf("other")!)).toBe(true);
  expect(canReact("A-t1")).toBe(false);
  setSession("access", "A", { status: "failed" });
  expect(canDelete("A-t1", msgOf("other")!)).toBe(false);
  expect(canDelete("A-t1", msgOf("mine")!)).toBe(true);
});

test("编辑：进行中显示新内容，成功后标记已编辑，重复的编辑事件结果不变", async () => {
  await setupMsgs();
  hold.add("update_message");
  const p = editMessage("A-t1", "mine", "新内容");
  expect(msgOf("mine")).toMatchObject({ content: "新内容", pending: "editing" });
  expect(await editMessage("A-t1", "mine", "再改")).toBe(false);
  release("update_message", null);
  expect(await p).toBe(true);
  expect(msgOf("mine")!.pending).toBeUndefined();
  expect(msgOf("mine")!.updatedAt).toBeGreaterThan(0);
  const ev = { rong_id: "mine", channel_id: "A-t1", content: "新内容", updated_at: 500, last_msg_content: "旧" };
  sys("message_updated", ev);
  sys("message_updated", ev);
  expect(msgOf("mine")).toMatchObject({ content: "新内容", updatedAt: 500 });
  expect(calls.filter((c) => c.cmd === "update_message").length).toBe(1);
});

test("编辑失败恢复原内容；不能编辑他人消息", async () => {
  await setupMsgs();
  auto.update_message = () => { throw { kind: "rejected", message: "40012" }; };
  expect(await editMessage("A-t1", "mine", "x")).toBe(false);
  expect(msgOf("mine")).toMatchObject({ content: "mine" });
  expect(msgOf("mine")!.pending).toBeUndefined();
  expect(msgOf("mine")!.updatedAt).toBeUndefined();
  expect(session.error).toContain("40012");
  calls.length = 0;
  expect(await editMessage("A-t1", "other", "x")).toBe(false);
  expect(calls.length).toBe(0);
});

test("删除：进行中标记，失败（403）恢复；成功后移除，重复删除事件忽略", async () => {
  await setupMsgs(VIEW | SEND | REACT | MANAGE);
  hold.add("delete_message");
  const p = deleteMessage("A-t1", "other");
  expect(msgOf("other")!.pending).toBe("deleting");
  release("delete_message", null);
  expect(await p).toBe(true);
  expect(msgOf("other")).toBeUndefined();
  sys("deleted_message", { rong_id: "other", id: "i-other", channel_id: "A-t1" });
  sys("deleted_message", { rong_id: "zzz", id: "mine", channel_id: "A-t1" });
  expect(listIds("A-t1")).toEqual(["mine"]);
  hold.clear();
  auto.delete_message = () => { throw { kind: "rejected", message: "403" }; };
  expect(await deleteMessage("A-t1", "mine")).toBe(false);
  expect(msgOf("mine")!.pending).toBeUndefined();
});

test("删除事件按 rong_id 移除并标记引用", async () => {
  auto.messages = () => pg([hist("a", 1), hist("b", 2, { quote: { rong_id: "a", type: 9, content: "x", author: { id: "u" } } })]);
  await selectGuild("A");
  sys("deleted_message", { rong_id: "a", id: "i-a", channel_id: "A-t1" });
  expect(listIds("A-t1")).toEqual(["b"]);
  expect(msgOf("b")!.quote!.gone).toBe(true);
});

test("回应：本端添加后重复事件不重复计数；他人事件按用户去重；降到 0 移除", async () => {
  await setupMsgs();
  expect(await toggleReaction("A-t1", "mine", { id: "🎉", name: "tada" })).toBe(true);
  expect(calls.find((c) => c.cmd === "reaction")!.args).toEqual({ msgId: "mine", emoji: "🎉", add: true });
  const ev = (type: string, user: string) => sys(type, { rong_id: "mine", channel_id: "A-t1", emoji: { id: "🎉", name: "tada" }, user_id: user });
  ev("add_reaction", "me");
  ev("add_reaction", "me");
  expect(msgOf("mine")!.reactions).toMatchObject([{ id: "🎉", count: 1, me: true }]);
  ev("add_reaction", "u2");
  ev("add_reaction", "u2");
  expect(msgOf("mine")!.reactions![0].count).toBe(2);
  ev("delete_reaction", "u2");
  ev("delete_reaction", "u2");
  expect(msgOf("mine")!.reactions![0].count).toBe(1);
  expect(await toggleReaction("A-t1", "mine", { id: "🎉", name: "tada" })).toBe(true);
  expect(calls.filter((c) => c.cmd === "reaction").slice(-1)[0].args.add).toBe(false);
  ev("delete_reaction", "me");
  expect(msgOf("mine")!.reactions).toEqual([]);
});

test("回应：历史已含本人回应时，重复的本人事件不改变计数；取消后计数减一", async () => {
  await setupMsgs();
  const ev = (type: string) => sys(type, { rong_id: "other", channel_id: "A-t1", emoji: { id: "👍", name: "thumbsup" }, user_id: "me" });
  ev("add_reaction");
  expect(msgOf("other")!.reactions![0]).toMatchObject({ count: 2, me: true });
  ev("delete_reaction");
  ev("delete_reaction");
  expect(msgOf("other")!.reactions![0]).toMatchObject({ count: 1, me: false });
});

test("回应失败回滚计数与 me；进行中不重复提交", async () => {
  await setupMsgs();
  hold.add("reaction");
  auto.reaction = () => { throw { kind: "rejected", message: "表情无效" }; };
  const p = toggleReaction("A-t1", "other", { id: "👍", name: "thumbsup" });
  expect(msgOf("other")!.reactions![0]).toMatchObject({ count: 1, me: false });
  expect(await toggleReaction("A-t1", "other", { id: "👍", name: "thumbsup" })).toBe(false);
  hold.clear();
  const i = pending.findIndex((x) => x.cmd === "reaction");
  pending.splice(i, 1)[0].resolve(Promise.reject({ kind: "rejected", message: "表情无效" }));
  expect(await p).toBe(false);
  expect(msgOf("other")!.reactions![0]).toMatchObject({ count: 2, me: true });
  expect(await toggleReaction("A-t1", "other", { id: "👍", name: "thumbsup" })).toBe(false);
  expect(msgOf("other")!.reactions![0]).toMatchObject({ count: 2, me: true });
  expect(await toggleReaction("A-t1", "other", { id: "🙃", name: "x" })).toBe(false);
  expect(msgOf("other")!.reactions!.map((r) => r.id)).toEqual(["👍"]);
});

test("回应请求期间可见进行中，失败后标记失败，成功后清除", async () => {
  await setupMsgs();
  hold.add("reaction");
  const p = toggleReaction("A-t1", "other", { id: "👍", name: "thumbsup" });
  expect(isReacting("A-t1", "other", "👍")).toBe(true);
  release("reaction", Promise.reject({ kind: "rejected", message: "x" }));
  expect(await p).toBe(false);
  expect(isReacting("A-t1", "other", "👍")).toBe(false);
  expect(reactFailed("A-t1", "other", "👍")).toBe(true);
  hold.clear();
  auto.reaction = () => ({});
  expect(await toggleReaction("A-t1", "other", { id: "👍", name: "thumbsup" })).toBe(true);
  expect(reactFailed("A-t1", "other", "👍")).toBe(false);
  expect(isReacting("A-t1", "other", "👍")).toBe(false);
});

test("退出登录后迟到的编辑、删除、回应结果不修改新会话", async () => {
  await setupMsgs(VIEW | SEND | REACT | MANAGE);
  hold.add("update_message");
  hold.add("delete_message");
  hold.add("reaction");
  const e = editMessage("A-t1", "mine", "旧会话");
  const d = deleteMessage("A-t1", "other");
  const r = toggleReaction("A-t1", "mine", { id: "🎉", name: "tada" });
  expect(await toggleReaction("A-t1", "other", { id: "👍", name: "thumbsup" })).toBe(false);
  await logout();
  setSession({ phase: "ready", me: { id: "me", name: "me", online: true }, guilds: [{ id: "A", name: "A", groups: [] }] });
  hold.clear();
  await setupMsgs(VIEW | SEND | REACT | MANAGE);
  for (const c of ["update_message", "delete_message", "reaction"]) {
    const i = pending.findIndex((x) => x.cmd === c);
    pending.splice(i, 1)[0].resolve(null);
  }
  expect([await e, await d, await r]).toEqual([false, false, false]);
  expect(listIds("A-t1")).toEqual(["mine", "other"]);
  expect(msgOf("mine")).toMatchObject({ content: "mine" });
  expect(msgOf("mine")!.reactions).toBeUndefined();
  expect(msgOf("mine")!.pending).toBeUndefined();
  expect(await toggleReaction("A-t1", "mine", { id: "🎉", name: "tada" })).toBe(true);
});

test("首次加载期间的删除、编辑与回应不被迟到的历史页覆盖", async () => {
  hold.add("messages");
  const p = selectGuild("A");
  await flush();
  await flush();
  sys("deleted_message", { rong_id: "a", id: "i-a", channel_id: "A-t1" });
  sys("updated_message", { rong_id: "b", channel_id: "A-t1", content: "b2", updated_at: 50 });
  sys("added_reaction", { rong_id: "b", channel_id: "A-t1", emoji: { id: "🎉", name: "tada" }, user_id: "u2" });
  release("messages", pg([hist("a", 1), hist("b", 2)]));
  await p;
  await flush();
  expect(listIds("A-t1")).toEqual(["b"]);
  expect(msgOf("b")).toMatchObject({ content: "b2", updatedAt: 50 });
  expect(msgOf("b")!.reactions).toMatchObject([{ id: "🎉", count: 1 }]);
});

test("补拉期间删除的消息不被旧页带回", async () => {
  auto.messages = () => pg([hist("a", 1), hist("b", 2)]);
  await selectGuild("A");
  await flush();
  hold.add("messages");
  const p = loadHistory("A-t1");
  await flush();
  sys("deleted_message", { rong_id: "a", id: "i-a", channel_id: "A-t1" });
  release("messages", pg([hist("a", 1), hist("b", 2), hist("c", 3)]));
  await p;
  expect(listIds("A-t1")).toEqual(["b", "c"]);
});

test("重连补拉以服务端副本更新已缓存消息的内容与回应", async () => {
  auto.messages = () => pg([hist("a", 1), hist("b", 2)]);
  await selectGuild("A");
  await flush();
  auto.messages = () => pg([hist("a", 1, { content: "a2", updated_at: 77, reactions: [{ emoji: { id: "👍", name: "t" }, count: 3, me: true }] }), hist("b", 2)]);
  await loadHistory("A-t1");
  expect(msgOf("a")).toMatchObject({ content: "a2", updatedAt: 77 });
  expect(msgOf("a")!.reactions).toMatchObject([{ id: "👍", count: 3, me: true }]);
});

test("删除最新消息后重新拉取频道列表", async () => {
  auto.messages = () => pg([m("a", 10), m("b", 20)]);
  await selectGuild("A");
  calls.length = 0;
  onEvent({ type: "SYS_MSG", content: JSON.stringify({ type: "deleted_message", body: { rong_id: "a", channel_id: "A-t1", guild_id: "A" } }) });
  await new Promise((r) => setTimeout(r, 350));
  expect(calls.some((c) => c.cmd === "channels")).toBe(false);
  onEvent({ type: "SYS_MSG", content: JSON.stringify({ type: "deleted_message", body: { rong_id: "b", channel_id: "A-t1", guild_id: "A" } }) });
  await new Promise((r) => setTimeout(r, 350));
  expect(calls.some((c) => c.cmd === "channels")).toBe(true);
});
