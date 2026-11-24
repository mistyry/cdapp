import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  VIEW,
  access,
  auto,
  calls,
  flush,
  hold,
  installSessionMocks,
  mem,
  mpage,
  pg,
  raw,
  release,
  resetKookSession,
  sysEv,
} from "./helpers/sessionFixture";

installSessionMocks();

const {
  session, setSession, selectGuild, selectChannel, openDm, send, canSend, logout,
  onGatewayStatus, onEvent, ensureMembers, loadMoreMembers, refreshMembers,
  sendBlock, loadFolders, toGroups, closeMembers,
} = await import("../session");
const { ui, setUi, currentKey } = await import("../ui");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const sysTo = (target: string, type: string, body: any) =>
  onEvent({ type: "SYS_MSG", channelType: "GROUP", toUserId: target, msgId: `${type}-${Math.random()}`, content: JSON.stringify({ type, body }) });
const subs = () => calls.filter((c) => c.cmd === "subscribe_members").map((c) => [c.args.channelId, c.args.start, c.args.end]);
const userList = (channelId: string, data: any[]) =>
  sysTo("A", "updated_user_list", { channel_id: channelId, start: 0, type: 2, user_list_data: { data } });
const ids2 = (c: { users?: { id: string }[] }) => (c.users ?? []).map((u) => u.id);
const voiceOf = (gid: string) => session.guilds.find((g) => g.id === gid)!.groups.flatMap((g) => g.channels).find((c) => c.type === "voice")!;
const textOf = (gid: string, id: string) => session.guilds.find((g) => g.id === gid)!.groups.flatMap((g) => g.channels).find((c) => c.id === id)!;
const pushCh = (channelId: string, msgId: string, extra: Record<string, unknown>) =>
  onEvent({ type: "CHANNEL_MSG", channelType: "GROUP", toUserId: channelId, msgId, msgTimestamp: Date.now(), fromUserId: "u", content: JSON.stringify({ content: "x", extra: JSON.stringify(extra) }) });

test("进入服务器选中首个文字频道", async () => {
  await selectGuild("A");
  expect(ui.target).toEqual({ kind: "channel", guildId: "A", channelId: "A-t1" });
});

test("快速切换 A、B，A 的迟到结果不改变 B", async () => {
  hold.add("channels");
  const a = selectGuild("A");
  const b = selectGuild("B");
  release("channels", [raw("B-t1", "b")], (a) => a.guildId === "B");
  await b;
  release("channels", [raw("A-t1", "a")], (a) => a.guildId === "A");
  await a;
  expect(ui.view).toBe("B");
  expect(ui.target).toEqual({ kind: "channel", guildId: "B", channelId: "B-t1" });
});

test("迟到的历史消息不切走当前频道", async () => {
  await selectGuild("A");
  hold.add("messages");
  const slow = selectChannel("A-t2");
  const b = selectGuild("B");
  await flush();
  release("messages", pg([]), (a) => a.channelId === "B-t1");
  await b;
  release("messages", pg([]), (a) => a.channelId === "A-t2");
  await slow;
  await flush();
  expect(ui.target).toMatchObject({ channelId: "B-t1" });
});

test("切到私信入口后不能向旧频道发送", async () => {
  await selectGuild("A");
  openDm();
  expect(ui.target.kind).toBe("none");
  expect(canSend()).toBe(false);
  expect(send(ui.target, "hi")).toBe(false);
  expect(calls.some((c) => c.cmd === "send_message")).toBe(false);
});

test("空服务器没有发送目标", async () => {
  await selectGuild("A");
  await selectGuild("gEmpty");
  expect(ui.target.kind).toBe("none");
  expect(canSend()).toBe(false);
});

test("语音频道和未知频道不能成为发送目标", async () => {
  await selectGuild("A");
  await selectChannel("A-voice");
  await selectChannel("nope");
  expect(ui.target).toMatchObject({ channelId: "A-t1" });
  expect(canSend({ kind: "channel", guildId: "A", channelId: "A-voice" })).toBe(false);
});

test("引用与草稿按频道隔离，退出登录后清空", async () => {
  await selectGuild("A");
  setUi("replies", currentKey(), { id: "q", author: "x", text: "y" });
  setUi("drafts", currentKey(), "draft");
  await selectChannel("A-t2");
  expect(ui.replies[currentKey()]).toBeUndefined();
  expect(ui.drafts[currentKey()]).toBeUndefined();
  await selectChannel("A-t1");
  expect(ui.replies[currentKey()]?.id).toBe("q");
  await logout();
  expect(ui.target.kind).toBe("none");
  expect(Object.keys(ui.drafts)).toEqual([]);
  expect(Object.keys(ui.replies)).toEqual([]);
});

test("回到服务器时恢复上次频道", async () => {
  await selectGuild("A");
  await selectChannel("A-t2");
  await selectGuild("B");
  await selectGuild("A");
  expect(ui.target).toMatchObject({ channelId: "A-t2" });
});

test("频道加载失败可见且可重试", async () => {
  auto.channels = () => { throw new Error("x"); };
  await selectGuild("A").catch(() => {});
  expect(session.guilds.find((g) => g.id === "A")?.failed).toBe(true);
});

test("频道分组按 level 排序，顶层频道与分组交错，孤立频道归入顶层", async () => {
  const g = toGroups([
    raw("c2", "分组2", 0, "", 5), raw("x", "x", 1, "c2", 2), raw("w", "w", 1, "c2", 1),
    raw("top1", "top1", 1, "", 1), raw("c1", "分组1", 0, "", 3), raw("v", "v", 2, "c1", 0),
    raw("orphan", "o", 1, "gone", 4), raw("top0", "top0", 1, "", 0), raw("odd", "", 7, "c1", 1),
  ]);
  expect(g.map((x) => [x.loose ? "_" : x.name, x.channels.map((c) => c.id)])).toEqual([
    ["_", ["top0", "top1"]], ["分组1", ["v", "odd"]], ["_", ["orphan"]], ["分组2", ["w", "x"]],
  ]);
  expect(g[1].channels[1]).toMatchObject({ type: "unknown", name: "未知频道（类型 7）" });
  expect(toGroups([])).toEqual([]);
});

test("未知类型频道不会被选为发送目标", async () => {
  auto.channels = () => [raw("A-odd", "odd", 7), raw("A-t", "t")];
  await selectGuild("A");
  expect(ui.target).toEqual({ kind: "channel", guildId: "A", channelId: "A-t" });
  await selectChannel("A-odd");
  expect(ui.target).toEqual({ kind: "channel", guildId: "A", channelId: "A-t" });
});

test("成员列表来自成员接口，包含未发言成员，按在线分组计数", async () => {
  auto.members = () => mpage([mem("1"), mem("2", false, "昵称")], 1, 1, 7, 9);
  await selectGuild("A");
  await ensureMembers();
  expect(session.members?.items.map((m) => m.id)).toEqual(["1", "2"]);
  expect([session.members?.online, session.members?.offline]).toEqual([7, 9]);
  expect(calls.find((c) => c.cmd === "members")?.args).toEqual({ guildId: "A", channelId: "A-t1", page: 1 });
});

test("成员翻页去重，到末页停止", async () => {
  auto.members = ({ page }) => (page === 1 ? mpage([mem("1"), mem("2")], 1, 2) : mpage([mem("2"), mem("3")], 2, 2));
  await selectGuild("A");
  await ensureMembers();
  await loadMoreMembers();
  await loadMoreMembers();
  expect(session.members?.items.map((m) => m.id)).toEqual(["1", "2", "3"]);
  expect(calls.filter((c) => c.cmd === "members").length).toBe(2);
});

test("切换频道丢弃旧成员列表与迟到结果", async () => {
  await selectGuild("A");
  hold.add("members");
  const a = ensureMembers();
  await selectGuild("B");
  const b = ensureMembers();
  expect(session.members?.guildId).toBe("B");
  expect(session.members?.items).toEqual([]);
  release("members", mpage([mem("a")]), (x) => x.guildId === "A");
  await a;
  release("members", mpage([mem("b")]), (x) => x.guildId === "B");
  await b;
  expect(session.members?.items.map((m) => m.id)).toEqual(["b"]);
});

test("成员加载失败可重试", async () => {
  auto.members = () => Promise.reject("x");
  await selectGuild("A");
  await ensureMembers();
  expect(session.members?.failed).toBe(true);
  auto.members = () => mpage([mem("1")]);
  await refreshMembers();
  expect(session.members?.items.length).toBe(1);
});

test("服务器昵称变化更新成员；其他服务器的事件不影响", async () => {
  auto.members = () => mpage([mem("42", true, "旧")]);
  await selectGuild("A");
  await ensureMembers();
  sysTo("B", "user_state_change", { user_id: 42, nickname: "错" });
  expect(session.members?.items[0].nickname).toBe("旧");
  sysTo("A", "user_state_change", { user_id: 42, nickname: "新" });
  expect(session.members?.items[0].nickname).toBe("新");
});

test("成员加入退出与角色变化重新拉取；本人角色变化刷新权限", async () => {
  let n = 0;
  auto.members = () => mpage([mem(String(++n))]);
  await selectGuild("A");
  await ensureMembers();
  sysTo("A", "joined_guild", { user_id: "9" });
  await flush();
  expect(session.members?.items[0].id).toBe("2");
  const before = calls.filter((c) => c.cmd === "guild_access").length;
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: VIEW });
  sysTo("A", "user_role_change", { guild_id: "A", user_id: "me", roles: [] });
  await flush();
  expect(calls.filter((c) => c.cmd === "guild_access").length).toBe(before + 1);
  expect(sendBlock()).toBe("denied");
});

test("同频道失败后不自动重复请求，重试由调用方发起", async () => {
  auto.members = () => Promise.reject("x");
  await selectGuild("A");
  await ensureMembers();
  await ensureMembers();
  await ensureMembers();
  expect(calls.filter((c) => c.cmd === "members").length).toBe(1);
  expect(session.members?.failed).toBe(true);
});

test("强制刷新取代进行中的请求，旧结果不覆盖新结果", async () => {
  await selectGuild("A");
  hold.add("members");
  const old = ensureMembers();
  await flush();
  const fresh = ensureMembers(true);
  await flush();
  release("members", mpage([mem("new")]), () => true);
  release("members", mpage([mem("new2")]), () => true);
  await Promise.all([old, fresh]);
  expect(session.members?.items.map((m) => m.id)).toEqual(["new2"]);
  expect(session.members?.loading).toBe(false);
});

test("翻页期间刷新：迟到的下一页不并入刷新后的列表", async () => {
  auto.members = ({ page }) => mpage([mem(`p${page}`)], page, 3);
  await selectGuild("A");
  await ensureMembers();
  hold.add("members");
  const more = loadMoreMembers();
  await flush();
  const fresh = ensureMembers(true);
  await flush();
  release("members", mpage([mem("r1")], 1, 3), (a) => a.page === 1);
  await fresh;
  release("members", mpage([mem("p2")], 2, 3), (a) => a.page === 2);
  await more;
  expect(session.members?.items.map((m) => m.id)).toEqual(["r1"]);
  expect(session.members?.page).toBe(1);
});

test("加载成员后订阅已加载区间，切换频道先取消旧订阅", async () => {
  auto.members = () => mpage([mem("1"), mem("2", false)]);
  setSession("gateway", "online");
  await selectGuild("A");
  await ensureMembers();
  expect(subs()).toEqual([["A-t1", 0, 1]]);
  await selectChannel("A-t2");
  await ensureMembers();
  expect(subs()).toEqual([["A-t1", 0, 1], ["A-t1", -1, -1], ["A-t2", 0, 1]]);
});

test("网关未就绪时不订阅", async () => {
  auto.members = () => mpage([mem("1")]);
  await selectGuild("A");
  await ensureMembers();
  expect(subs()).toEqual([]);
});

test("updated_user_list 更新在线状态与人数，其他频道的推送忽略", async () => {
  auto.members = () => mpage([mem("1"), mem("2", false)], 1, 1, 1, 1);
  setSession("gateway", "online");
  await selectGuild("A");
  await ensureMembers();
  userList("A-t2", [{ id: 2, online: true }]);
  expect(session.members?.items.find((m) => m.id === "2")?.online).toBe(false);
  userList("A-t1", [{ id: 2, online: true, nickname: "新" }]);
  expect(session.members?.items.map((m) => [m.id, m.online])).toEqual([["1", true], ["2", true]]);
  expect([session.members?.online, session.members?.offline]).toEqual([2, 0]);
  expect(session.members?.items[1].nickname).toBe("新");
  userList("A-t1", [{ id: 1, online: false }]);
  expect(session.members?.items.map((m) => m.id)).toEqual(["2", "1"]);
  expect([session.members?.online, session.members?.offline]).toEqual([1, 1]);
});

test("关闭成员栏与离开频道取消订阅", async () => {
  auto.members = () => mpage([mem("1")]);
  setSession("gateway", "online");
  await selectGuild("A");
  await ensureMembers();
  closeMembers();
  expect(subs()[subs().length - 1]).toEqual(["A-t1", -1, -1]);
  expect(session.members).toBeNull();
});

test("新网关会话后重新订阅", async () => {
  auto.members = () => mpage([mem("1")]);
  setSession("gateway", "online");
  await selectGuild("A");
  await ensureMembers();
  onGatewayStatus({ state: "ready", kind: "rebuilt" });
  for (let i = 0; i < 6; i++) await flush();
  expect(subs().filter((s) => s[1] === 0).length).toBe(2);
});

test("服务器文件夹：读取、失败降级与迟到结果", async () => {
  auto.guild_folders = () => ({ bad: true });
  await loadFolders();
  expect(session.folders).toEqual([]);
  expect(session.foldersFailed).toBe(false);
  hold.add("guild_folders");
  const first = loadFolders();
  const second = loadFolders();
  release("guild_folders", [{ id: "f", name: "n", color: null, guild_ids: ["g1"] }]);
  release("guild_folders", [{ id: "", name: "", color: null, guild_ids: ["g1"] }]);
  await Promise.all([first, second]);
  expect(session.folders).toEqual([{ id: "", name: "", color: null, guildIds: ["g1"] }]);
  hold.clear();
  auto.guild_folders = () => { throw new Error("x"); };
  await loadFolders();
  expect(session.foldersFailed).toBe(true);
  expect(session.folders).toEqual([{ id: "", name: "", color: null, guildIds: ["g1"] }]);
  hold.add("guild_folders");
  const late = loadFolders();
  await logout();
  release("guild_folders", [{ id: "f", name: "n", color: null, guild_ids: ["g1"] }]);
  await late;
  expect(session.folders).toBeNull();
  expect(calls.some((c) => c.cmd === "guild_folders" && c.args)).toBe(false);
});

test("频道列表中的语音成员显示在频道下", async () => {
  auto.channels = ({ guildId }) => [{ ...raw(`${guildId}-voice`, "v", 2), users: [{ id: "u1", username: "a", nickname: "甲", identifyNum: "1", avatar: "" }] }, raw(`${guildId}-t1`, "t1")];
  await selectGuild("A");
  expect(voiceOf("A").users?.map((u) => [u.id, u.name])).toEqual([["u1", "甲"]]);
});

test("进出语音频道事件更新成员，加入其他频道时从原频道移出", async () => {
  auto.channels = ({ guildId }) => [raw(`${guildId}-voice`, "v", 2), raw(`${guildId}-voice2`, "v2", 2), raw(`${guildId}-t1`, "t1")];
  await selectGuild("A");
  const voices = () => session.guilds[0].groups.flatMap((g) => g.channels).filter((c) => c.type === "voice");
  onEvent(sysEv("joined_channel", { id: "u2", username: "b", channel: { id: "A-voice", guild_id: "A" } }));
  expect(ids2(voices()[0])).toEqual(["u2"]);
  onEvent(sysEv("joined_channel", { id: "u2", username: "b", nickname: "乙", channel: { id: "A-voice", guild_id: "A" } }));
  expect(voices()[0].users?.map((u) => u.name)).toEqual(["乙"]);
  onEvent(sysEv("joined_channel", { id: "u2", username: "b", channel: { id: "A-voice2", guild_id: "A" } }));
  expect(ids2(voices()[0])).toEqual([]);
  expect(ids2(voices()[1])).toEqual(["u2"]);
  onEvent(sysEv("exited_channel", { id: "u2", channel: { id: "A-voice2", guild_id: "A" } }));
  expect(ids2(voices()[1])).toEqual([]);
});

test("未加载服务器的进出事件被忽略", () => {
  const before = JSON.stringify(session.guilds);
  onEvent(sysEv("joined_channel", { id: "u3", channel: { id: "x", guild_id: "zz" } }));
  expect(JSON.stringify(session.guilds)).toBe(before);
});

test("频道预览取自频道列表并随推送更新", async () => {
  auto.channels = ({ guildId }) => [{ ...raw(`${guildId}-t1`, "t1"), preview: "甲：旧" }, raw(`${guildId}-t2`, "t2")];
  await selectGuild("A");
  expect(textOf("A", "A-t1").preview).toBe("甲：旧");
  expect(textOf("A", "A-t2").preview).toBeUndefined();
  pushCh("A-t2", "m-new", { author: { id: "u", username: "u", nickname: "服务器昵称" }, last_msg_content: "服务器昵称：新" });
  expect(textOf("A", "A-t2").preview).toBe("服务器昵称：新");
  pushCh("A-t1", "m-open", { author: { id: "u", username: "u", nickname: "服务器昵称" }, last_msg_content: "服务器昵称：x" });
  expect(session.messages["A-t1"]?.slice(-1)[0]?.name).toBe("服务器昵称");
});
