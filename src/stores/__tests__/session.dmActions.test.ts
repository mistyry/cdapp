import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  CODE_A,
  auto,
  calls,
  chat,
  dmMsg,
  flush,
  hold,
  installSessionMocks,
  pg,
  pm,
  pmStr,
  release,
  resetKookSession,
  setupDmA,
  sysEv,
} from "./helpers/sessionFixture";

installSessionMocks();

const {
  session, setSession, openDm, canSend, logout, verify, onGatewayStatus, onEvent,
  editMessage, deleteMessage, toggleReaction, canEdit, canDelete, canReact,
  stageFiles, submit, selectDm, loadDmHistory, dmKey, msgKey,
} = await import("../session");
const { ui } = await import("../ui");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const DM = { kind: "dm" as const, chatId: CODE_A };

test("私信发送只走私信接口，以对方用户 ID 发送并带引用；本端回显与网关回显去重，不计未读", async () => {
  await setupDmA(openDm, selectDm);
  auto.send_direct = () => ({ id: "m2", code: CODE_A, createAt: 10 });
  expect(canSend()).toBe(true);
  expect(submit(DM, "你好", { id: "d1", author: "u1", text: "d1" })).toBe(true);
  await flush();
  const c = calls.find((x) => x.cmd === "send_direct")!;
  expect(c.args).toEqual({ userId: "u1", kind: 9, content: "你好", quote: "d1" });
  expect(calls.some((x) => x.cmd === "send_message")).toBe(false);
  expect(session.messages[dmKey(CODE_A)].map((m) => m.id)).toEqual(["d1", "m1", "m2"]);
  expect(session.outbox[dmKey(CODE_A)]).toEqual([]);
  expect(session.dms[0]).toMatchObject({ preview: "你好", latestAt: 10, unread: 0 });
  onEvent(pmStr(CODE_A, "m2", 10, "me"));
  expect(session.messages[dmKey(CODE_A)].filter((m) => m.id === "m2").length).toBe(1);
  expect(session.dms[0].unread).toBe(0);
  expect(session.messages[CODE_A]).toBeUndefined();
});

test("私信附件以类型 2/4 经私信接口发送；系统会话与未知会话不能发送", async () => {
  await setupDmA(openDm, selectDm);
  auto.upload = () => ({ url: "https://img.example/a.png" });
  auto.send_direct = ({ kind }) => ({ id: `f${kind}`, code: CODE_A, createAt: 20 });
  expect(stageFiles(DM, [new File(["x"], "a.png", { type: "image/png" })])).toEqual([]);
  expect(ui.staged[`dm:${CODE_A}`][0].channelId).toBe(dmKey(CODE_A));
  expect(submit(DM, "", undefined)).toBe(true);
  for (let i = 0; i < 5; i++) await flush();
  expect(calls.filter((x) => x.cmd === "send_direct").map((x) => x.args.kind)).toEqual([2]);
  expect(calls.some((x) => x.cmd === "send_message")).toBe(false);
  expect(session.messages[dmKey(CODE_A)].some((m) => m.id === "f2")).toBe(true);
  expect(canSend({ kind: "dm", chatId: "z".repeat(32) })).toBe(false);
  setSession("dms", 0, "target", "system", true);
  expect(canSend()).toBe(false);
  expect(submit(DM, "x")).toBe(false);
});

test("私信发送结果不确定时按私信历史核对，不重发也不查频道", async () => {
  await setupDmA(openDm, selectDm);
  auto.send_direct = () => Promise.reject({ kind: "uncertain", message: "超时" });
  submit(DM, "嗨");
  await flush();
  const o = session.outbox[dmKey(CODE_A)][0];
  expect(o.status).toBe("uncertain");
  auto.dm_messages = () => pg([dmMsg("d1", 1), { ...dmMsg("m9", Date.now() + 1, "me"), content: "嗨" }]);
  await verify(dmKey(CODE_A), o.localId);
  expect(calls.filter((x) => x.cmd === "send_direct").length).toBe(1);
  expect(calls.some((x) => x.cmd === "messages")).toBe(false);
  expect(session.messages[dmKey(CODE_A)].some((m) => m.id === "m9")).toBe(true);
  expect(session.outbox[dmKey(CODE_A)][0]).toMatchObject({ status: "uncertain", error: "无法确认发送结果" });
});

test("私信编辑删除只对本人消息开放，走私信接口；对方消息给出明确提示且不请求", async () => {
  await setupDmA(openDm, selectDm);
  const k = dmKey(CODE_A);
  const [other, mine] = session.messages[k];
  expect(canEdit(k, mine)).toBe(true);
  expect(canDelete(k, mine)).toBe(true);
  expect(canEdit(k, other)).toBe(false);
  expect(canDelete(k, other)).toBe(false);
  expect(canReact(k)).toBe(true);
  expect(await editMessage(k, "d1", "改")).toBe(false);
  expect(session.error).toContain("不能编辑对方");
  expect(await deleteMessage(k, "d1")).toBe(false);
  expect(session.error).toContain("不能删除对方");
  expect(await editMessage(k, "m1", "新内容")).toBe(true);
  expect(calls.find((x) => x.cmd === "update_dm_message")!.args).toEqual({ msgId: "m1", content: "新内容" });
  expect(await deleteMessage(k, "m1")).toBe(true);
  expect(calls.find((x) => x.cmd === "delete_dm_message")!.args).toEqual({ msgId: "m1" });
  expect(calls.some((x) => ["update_message", "delete_message"].includes(x.cmd))).toBe(false);
  expect(session.messages[k].map((m) => m.id)).toEqual(["d1"]);
  onEvent(sysEv("private_message_deleted", { id: "1", code: CODE_A, rong_id: "m1", author_id: 1 }));
  onEvent(pmStr(CODE_A, "m1", 2, "me"));
  expect(session.messages[k].map((m) => m.id)).toEqual(["d1"]);
});

test("私信回应走私信接口；本端回应后的重复事件与他人事件按用户去重", async () => {
  await setupDmA(openDm, selectDm);
  const k = dmKey(CODE_A);
  expect(await toggleReaction(k, "d1", { id: "👍", name: "👍" })).toBe(true);
  expect(calls.find((x) => x.cmd === "dm_reaction")!.args).toEqual({ msgId: "d1", emoji: "👍", add: true });
  expect(calls.some((x) => x.cmd === "reaction")).toBe(false);
  const ev = (type: string, user: number) => sysEv(type, { code: CODE_A, rong_id: "d1", emoji: { id: "👍", name: "👍" }, user_id: user });
  onEvent({ ...ev("private_add_reaction", 0), content: JSON.stringify({ type: "private_add_reaction", body: { code: CODE_A, rong_id: "d1", emoji: { id: "👍", name: "👍" }, user_id: "me" } }) });
  onEvent(ev("private_add_reaction", 7));
  onEvent(ev("private_add_reaction", 7));
  expect(session.messages[k][0].reactions).toMatchObject([{ id: "👍", count: 2, me: true }]);
  onEvent(ev("private_delete_reaction", 7));
  onEvent(ev("private_delete_reaction", 7));
  expect(session.messages[k][0].reactions).toMatchObject([{ count: 1 }]);
  auto.dm_reaction = () => Promise.reject({ kind: "rejected", message: "消息已删除" });
  expect(await toggleReaction(k, "d1", { id: "❤", name: "❤" })).toBe(false);
  expect(session.messages[k][0].reactions!.some((r) => r.id === "❤")).toBe(false);
});

test("对方编辑与删除事件按 code 与 rong_id 生效，重复事件幂等，不影响同 ID 频道", async () => {
  await setupDmA(openDm, selectDm);
  const k = dmKey(CODE_A);
  const up = sysEv("private_message_updated", { code: CODE_A, rong_id: "d1", type: 9, author_id: "u1", target_id: "me", content: "改过 **了**", updated_at: 99 });
  onEvent(up);
  onEvent(up);
  expect(session.messages[k][0]).toMatchObject({ content: "改过 **了**", updatedAt: 99 });
  onEvent(sysEv("private_message_updated", { code: CODE_A, rong_id: "m1", type: 9, content: "最后一条", updated_at: 100 }));
  expect(session.dms[0].preview).toBe("最后一条");
  onEvent(sysEv("private_message_deleted", { id: "1", code: CODE_A, rong_id: "d1", author_id: 1 }));
  onEvent(sysEv("private_message_deleted", { id: "1", code: CODE_A, rong_id: "d1", author_id: 1 }));
  expect(session.messages[k].map((m) => m.id)).toEqual(["m1"]);
});

test("推送 extra 为 JSON 字符串时正确路由并解析引用", async () => {
  await setupDmA(openDm, selectDm);
  onEvent(pmStr(CODE_A, "d3", 30, "u1", { quote: { id: "x", rong_id: "m1", type: 1, content: "m1", author: { id: "me", username: "me" } } }));
  const m = session.messages[dmKey(CODE_A)].find((x) => x.id === "d3")!;
  expect(m.quote).toMatchObject({ id: "m1", authorId: "me" });
  expect(session.dms[0].latestAt).toBe(30);
});

test("首次加载私信历史期间到达的删除、编辑与新消息不被迟到的旧页覆盖", async () => {
  auto.dm_chats = () => ({ items: [chat(CODE_A, "u1", 2)], page: 1, pageTotal: 1, total: 1 });
  openDm();
  await flush();
  hold.add("dm_messages");
  const p = selectDm(CODE_A);
  await flush();
  onEvent(sysEv("private_message_deleted", { id: "1", code: CODE_A, rong_id: "d1" }));
  onEvent(sysEv("private_message_updated", { code: CODE_A, rong_id: "d2", content: "新", updated_at: 5 }));
  onEvent(pmStr(CODE_A, "d4", 40));
  release("dm_messages", pg([dmMsg("d1", 1), dmMsg("d2", 2)]));
  await p;
  const list = session.messages[dmKey(CODE_A)];
  expect(list.map((m) => m.id)).toEqual(["d2", "d4"]);
  expect(list[0]).toMatchObject({ content: "新", updatedAt: 5 });
});

test("重连补拉：断线期间对方删除与编辑的消息以服务端为准", async () => {
  await setupDmA(openDm, selectDm, [dmMsg("d1", 1), dmMsg("d2", 2), dmMsg("d3", 3)]);
  auto.dm_messages = () => pg([dmMsg("d1", 1), { ...dmMsg("d3", 3), content: "改", updated_at: 9 }, dmMsg("d5", 5)]);
  onGatewayStatus({ state: "ready", kind: "rebuilt" });
  for (let i = 0; i < 6; i++) await flush();
  const list = session.messages[dmKey(CODE_A)];
  expect(list.map((m) => m.id)).toEqual(["d1", "d3", "d5"]);
  expect(list[1]).toMatchObject({ content: "改", updatedAt: 9 });
});

test("私信操作在退出登录后迟到返回不改变新会话；私信与频道的待发消息互不串", async () => {
  await setupDmA(openDm, selectDm);
  hold.add("send_direct");
  submit(DM, "旧账号");
  await flush();
  await logout();
  setSession({ phase: "ready", me: { id: "me", name: "me", online: true } });
  release("send_direct", { id: "late", code: CODE_A, createAt: 50 });
  await flush();
  expect(session.messages[dmKey(CODE_A)]).toBeUndefined();
  expect(session.outbox[dmKey(CODE_A)] ?? []).toEqual([]);
  expect(msgKey({ kind: "dm", chatId: CODE_A })).toBe(dmKey(CODE_A));
  expect(msgKey({ kind: "channel", guildId: "A", channelId: CODE_A })).toBe(CODE_A);
});

test("私信补偿删除末尾消息与完整空历史", async () => {
  await setupDmA(openDm, selectDm, [dmMsg("d1", 1), dmMsg("d2", 2)]);
  auto.dm_messages = () => pg([dmMsg("d1", 1)]);
  await loadDmHistory(CODE_A);
  expect(session.messages[dmKey(CODE_A)].map((m) => m.id)).toEqual(["d1"]);
  auto.dm_messages = () => pg([]);
  await loadDmHistory(CODE_A);
  expect(session.messages[dmKey(CODE_A)]).toEqual([]);
});

test("私信空历史补偿保留请求期间的新消息和编辑", async () => {
  await setupDmA(openDm, selectDm, [dmMsg("d1", 1), dmMsg("d2", 2)]);
  hold.add("dm_messages");
  const pendingHistory = loadDmHistory(CODE_A);
  onEvent(pm(CODE_A, "live", 3));
  onEvent(sysEv("private_message_updated", { code: CODE_A, rong_id: "d1", content: "changed", updated_at: 4 }));
  release("dm_messages", pg([]));
  await pendingHistory;
  expect(session.messages[dmKey(CODE_A)].map((m) => m.id)).toEqual(["d1", "live"]);
  expect(session.messages[dmKey(CODE_A)][0].content).toBe("changed");
});

test("私信有限历史页保留同毫秒边界消息", async () => {
  await setupDmA(openDm, selectDm, [dmMsg("boundary", 10), dmMsg("same-time", 10), dmMsg("gone", 20)]);
  auto.dm_messages = () => pg([dmMsg("boundary", 10), dmMsg("new", 30)], false);
  await loadDmHistory(CODE_A);
  expect(session.messages[dmKey(CODE_A)].map((m) => m.id)).toEqual(["boundary", "same-time", "new"]);
});
