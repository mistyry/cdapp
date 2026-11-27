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
  release,
  resetKookSession,
} from "./helpers/sessionFixture";

installSessionMocks();

const {
  session, setSession, selectGuild, selectChannel, logout,
  onGatewayStatus, onEvent, ensureMembers, loadMoreMembers, refreshMembers,
  sendBlock, closeMembers,
} = await import("../session");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const sysTo = (target: string, type: string, body: any) =>
  onEvent({ type: "SYS_MSG", channelType: "GROUP", toUserId: target, msgId: `${type}-${Math.random()}`, content: JSON.stringify({ type, body }) });
const subs = () => calls.filter((c) => c.cmd === "subscribe_members").map((c) => [c.args.channelId, c.args.start, c.args.end]);
const userList = (channelId: string, data: any[]) =>
  sysTo("A", "updated_user_list", { channel_id: channelId, start: 0, type: 2, user_list_data: { data } });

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

test("updated_user_list 同步成员游戏与音乐动态，离线或清空时移除", async () => {
  auto.members = () => mpage([mem("1"), mem("2")], 1, 1, 2, 0);
  setSession("gateway", "online");
  await selectGuild("A");
  await ensureMembers();
  userList("A-t1", [
    { id: 1, online: true, game: { id: 3, name: "英雄联盟", game_type: 0 } },
    { id: 2, online: true, music: { software: "cloudmusic", singer: "周杰伦", music_name: "晴天" } },
  ]);
  expect(session.members?.items[0].activity).toEqual({ kind: "game", name: "英雄联盟" });
  expect(session.members?.items[1].activity).toEqual({ kind: "music", name: "晴天", detail: "周杰伦" });
  userList("A-t1", [
    { id: 1, online: true, game: { id: 9, name: "Photoshop", game_type: 6 } },
    { id: 2, online: true, music: null },
  ]);
  expect(session.members?.items[0].activity).toEqual({ kind: "application", name: "Photoshop" });
  expect(session.members?.items[1].activity).toBeUndefined();
  userList("A-t1", [{ id: 1, online: false, game: { id: 9, name: "Photoshop", game_type: 6 } }]);
  expect(session.members?.items.find((m) => m.id === "1")?.activity).toBeUndefined();
});

test("hidden 游戏跳过并回退音乐，user_state_change 离线不挂活动且单字段清空不误伤", async () => {
  auto.members = () => mpage([mem("1", true), mem("2", false)], 1, 1, 1, 1);
  setSession("gateway", "online");
  await selectGuild("A");
  await ensureMembers();

  userList("A-t1", [
    {
      id: 1,
      online: true,
      game: { id: 3, name: "英雄联盟", game_type: 0, hidden: true },
      music: { software: "cloudmusic", singer: "周杰伦", music_name: "晴天" },
    },
  ]);
  expect(session.members?.items.find((m) => m.id === "1")?.activity).toEqual({
    kind: "music",
    name: "晴天",
    detail: "周杰伦",
  });

  sysTo("A", "user_state_change", { user_id: 2, game: { id: 3, name: "英雄联盟", game_type: 0 } });
  expect(session.members?.items.find((m) => m.id === "2")?.activity).toBeUndefined();

  sysTo("A", "user_state_change", { user_id: 1, game: null });
  expect(session.members?.items.find((m) => m.id === "1")?.activity).toEqual({
    kind: "music",
    name: "晴天",
    detail: "周杰伦",
  });

  sysTo("A", "user_state_change", { user_id: 1, music: null });
  expect(session.members?.items.find((m) => m.id === "1")?.activity).toBeUndefined();

  sysTo("A", "user_state_change", { user_id: 1, game: { id: 3, name: "英雄联盟", game_type: 0 } });
  expect(session.members?.items.find((m) => m.id === "1")?.activity).toEqual({
    kind: "game",
    name: "英雄联盟",
  });
  sysTo("A", "user_state_change", { user_id: 1, music: null });
  expect(session.members?.items.find((m) => m.id === "1")?.activity).toEqual({
    kind: "game",
    name: "英雄联盟",
  });
  sysTo("A", "user_state_change", { user_id: 1, online: false });
  expect(session.members?.items.find((m) => m.id === "1")?.activity).toBeUndefined();
});

test("静默刷新在加载中跳过、失败不标 failed、超 4 页大域保留尾段不截断", async () => {
  let round = 0;
  auto.members = ({ page }) => {
    const label = round > 0 && page <= 4 ? `刷新-${page}` : `原始-${page}`;
    return mpage([mem(`p${page}`, true, label)], page, 6, 6, 0);
  };
  await selectGuild("A");
  await ensureMembers();
  for (let p = 2; p <= 6; p++) await loadMoreMembers();
  expect(session.members?.page).toBe(6);
  expect(session.members?.items.map((x) => x.id)).toEqual(["p1", "p2", "p3", "p4", "p5", "p6"]);

  setSession("members", "loading", true);
  const beforeCalls = calls.filter((c) => c.cmd === "members").length;
  await refreshMembers(true);
  expect(calls.filter((c) => c.cmd === "members").length).toBe(beforeCalls);
  setSession("members", "loading", false);

  auto.members = () => Promise.reject("network");
  await refreshMembers(true);
  expect(session.members?.failed).toBe(false);
  expect(session.members?.items.map((x) => x.id)).toEqual(["p1", "p2", "p3", "p4", "p5", "p6"]);

  round = 1;
  auto.members = ({ page }) => {
    const label = page <= 4 ? `刷新-${page}` : `原始-${page}`;
    return mpage([mem(`p${page}`, true, label)], page, 6, 6, 0);
  };
  await refreshMembers(true);
  expect(session.members?.page).toBe(6);
  expect(session.members?.items.map((x) => x.id)).toEqual(["p1", "p2", "p3", "p4", "p5", "p6"]);
  expect(session.members?.items[0].nickname).toBe("刷新-1");
  expect(session.members?.items[4].nickname).toBe("原始-5");
  expect(session.members?.items[5].nickname).toBe("原始-6");

  auto.members = ({ page }) => mpage([mem(`p${page}`, true, `收缩-${page}`)], page, 2, 2, 0);
  await refreshMembers(true);
  expect(session.members?.page).toBe(2);
  expect(session.members?.pageTotal).toBe(2);
  expect(session.members?.items.map((x) => x.id)).toEqual(["p1", "p2"]);
  expect(session.members?.items.map((x) => x.nickname)).toEqual(["收缩-1", "收缩-2"]);
});

test("大域静默刷新缩页截断超出尾段且连续刷新偏移不漂移", async () => {
  auto.members = ({ page }) => mpage([mem(`p${page}`, true, `原始-${page}`)], page, 6, 6, 0);
  await selectGuild("A");
  await ensureMembers();
  for (let p = 2; p <= 6; p++) await loadMoreMembers();
  expect(session.members?.page).toBe(6);

  auto.members = ({ page }) => mpage([mem(`p${page}`, true, `一刷-${page}`)], page, 5, 5, 0);
  await refreshMembers(true);
  expect(session.members?.page).toBe(5);
  expect(session.members?.pageTotal).toBe(5);
  expect(session.members?.items.map((x) => x.id)).toEqual(["p1", "p2", "p3", "p4", "p5"]);
  expect(session.members?.items[4].nickname).toBe("原始-5");

  auto.members = ({ page }) =>
    page === 1
      ? mpage([mem("p1a", true, "二刷-1a"), mem("p1b", true, "二刷-1b")], 1, 5, 6, 0)
      : mpage([mem(`p${page}`, true, `二刷-${page}`)], page, 5, 6, 0);
  await refreshMembers(true);
  expect(session.members?.page).toBe(5);
  expect(session.members?.pageTotal).toBe(5);
  expect(session.members?.items.map((x) => x.id)).toEqual(["p1a", "p1b", "p2", "p3", "p4", "p5"]);
  expect(session.members?.items[5].nickname).toBe("原始-5");

  auto.members = ({ page }) => mpage([mem(`p${page}`, true, `三刷-${page}`)], page, 5, 5, 0);
  await refreshMembers(true);
  expect(session.members?.page).toBe(5);
  expect(session.members?.items.map((x) => x.id)).toEqual(["p1", "p2", "p3", "p4", "p5"]);
  expect(session.members?.items[4].nickname).toBe("原始-5");
});

test("静默刷新遇空页中断时不拼接错位尾段且偏移与页码一致", async () => {
  auto.members = ({ page }) => mpage([mem(`p${page}`, true, `原始-${page}`)], page, 6, 6, 0);
  await selectGuild("A");
  await ensureMembers();
  for (let p = 2; p <= 6; p++) await loadMoreMembers();

  const before = calls.filter((c) => c.cmd === "members").length;
  auto.members = ({ page }) =>
    page === 1 ? mpage([mem("r1", true, "新-1")], 1, 6, 6, 0) : mpage([], page, 6, 6, 0);
  await refreshMembers(true);
  expect(calls.filter((c) => c.cmd === "members").length - before).toBe(2);
  expect(session.members?.items.map((x) => x.id)).toEqual(["r1"]);
  expect(session.members?.page).toBe(2);
  expect(session.members?.pageTotal).toBe(6);

  auto.members = ({ page }) => mpage([mem(`r${page}`, true, `补-${page}`)], page, 6, 6, 0);
  await loadMoreMembers();
  await loadMoreMembers();
  await loadMoreMembers();
  expect(session.members?.page).toBe(5);
  expect(session.members?.items.map((x) => x.id)).toEqual(["r1", "r3", "r4", "r5"]);

  auto.members = ({ page }) => mpage([mem(`f${page}`, true, `稳-${page}`)], page, 6, 6, 0);
  await refreshMembers(true);
  expect(session.members?.page).toBe(5);
  expect(session.members?.items.map((x) => x.id)).toEqual(["f1", "f2", "f3", "f4", "r5"]);

  await loadMoreMembers();
  auto.members = ({ page }) =>
    page <= 3 ? mpage([mem(`e${page}`)], page, 6, 6, 0) : mpage([], page, 6, 6, 0);
  await refreshMembers(true);
  expect(session.members?.page).toBe(4);
  expect(session.members?.items.map((x) => x.id)).toEqual(["e1", "e2", "e3"]);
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

test("翻页遇空页且总页数增长时停止空转，静默刷新恢复后可连续加载全页", async () => {
  auto.members = ({ page }) =>
    page === 1 ? mpage([mem("p1")], 1, 5, 5, 0) : mpage([], page, 6, 6, 0);
  await selectGuild("A");
  await ensureMembers();
  await loadMoreMembers();
  expect(session.members?.page).toBe(1);
  expect(session.members?.pageTotal).toBe(1);
  expect(session.members?.items.map((x) => x.id)).toEqual(["p1"]);

  const before = calls.filter((c) => c.cmd === "members").length;
  await loadMoreMembers();
  expect(calls.filter((c) => c.cmd === "members").length).toBe(before);

  auto.members = ({ page }) => mpage([mem(`r${page}`)], page, 6, 6, 0);
  await refreshMembers(true);
  expect(session.members?.page).toBe(1);
  expect(session.members?.pageTotal).toBe(6);

  const pagesBefore = calls.filter((c) => c.cmd === "members").length;
  for (let p = 2; p <= 6; p++) await loadMoreMembers();
  expect(calls.filter((c) => c.cmd === "members").slice(pagesBefore).map((c) => c.args.page)).toEqual([2, 3, 4, 5, 6]);
  expect(session.members?.page).toBe(6);
  expect(session.members?.pageTotal).toBe(6);
  expect(session.members?.items.map((x) => x.id)).toEqual(["r1", "r2", "r3", "r4", "r5", "r6"]);
});

test("翻页遇空页且总页数缩小时保持不变量且不丢已加载成员，静默刷新后收缩", async () => {
  auto.members = ({ page }) =>
    page <= 5 ? mpage([mem(`p${page}`)], page, 6, 6, 0) : mpage([], page, 4, 4, 0);
  await selectGuild("A");
  await ensureMembers();
  for (let p = 2; p <= 6; p++) await loadMoreMembers();
  expect(session.members?.page).toBe(5);
  expect(session.members?.pageTotal).toBe(5);
  expect(session.members?.items.map((x) => x.id)).toEqual(["p1", "p2", "p3", "p4", "p5"]);

  const before = calls.filter((c) => c.cmd === "members").length;
  await loadMoreMembers();
  expect(calls.filter((c) => c.cmd === "members").length).toBe(before);

  auto.members = ({ page }) => mpage([mem(`s${page}`)], page, 4, 4, 0);
  await refreshMembers(true);
  expect(session.members?.page).toBe(4);
  expect(session.members?.pageTotal).toBe(4);
  expect(session.members?.items.map((x) => x.id)).toEqual(["s1", "s2", "s3", "s4"]);
});

test("翻页返回非空页但服务端总页数小于当前页码时保持页码与总页数一致", async () => {
  auto.members = ({ page }) =>
    page < 3 ? mpage([mem(`p${page}`)], page, 3, 3, 0) : mpage([mem("p3")], 3, 2, 3, 0);
  await selectGuild("A");
  await ensureMembers();
  await loadMoreMembers();
  await loadMoreMembers();
  expect(session.members?.page).toBe(3);
  expect(session.members?.pageTotal).toBe(3);
  expect(session.members?.items.map((x) => x.id)).toEqual(["p1", "p2", "p3"]);

  const before = calls.filter((c) => c.cmd === "members").length;
  await loadMoreMembers();
  expect(calls.filter((c) => c.cmd === "members").length).toBe(before);
});

test("大域静默刷新跨段去重不引起页偏移漂移，后续缩页精确截断末页", async () => {
  const twoPerPage = (prefix: string, total: number, label: string, override?: Record<number, string[]>) =>
    ({ page }: { page: number }) => {
      const ids = override?.[page] ?? [`${prefix}${page}a`, `${prefix}${page}b`];
      return mpage(ids.map((id) => mem(id, true, `${label}-${id}`)), page, total, total * 2, 0);
    };

  auto.members = twoPerPage("p", 6, "初");
  await selectGuild("A");
  await ensureMembers();
  for (let p = 2; p <= 6; p++) await loadMoreMembers();
  expect(session.members?.items.length).toBe(12);

  auto.members = twoPerPage("p", 6, "一刷", { 4: ["p4a", "p5a"] });
  await refreshMembers(true);
  expect(session.members?.page).toBe(6);
  expect(session.members?.items.map((x) => x.id)).toEqual([
    "p1a", "p1b", "p2a", "p2b", "p3a", "p3b", "p4a", "p5a", "p5b", "p6a", "p6b",
  ]);
  expect(session.members?.items.find((x) => x.id === "p5a")?.nickname).toBe("一刷-p5a");
  expect(session.members?.items.find((x) => x.id === "p5b")?.nickname).toBe("初-p5b");

  auto.members = twoPerPage("p", 5, "二刷", { 4: ["p4a", "p5a"] });
  await refreshMembers(true);
  expect(session.members?.page).toBe(5);
  expect(session.members?.pageTotal).toBe(5);
  expect(session.members?.items.map((x) => x.id)).toEqual([
    "p1a", "p1b", "p2a", "p2b", "p3a", "p3b", "p4a", "p5a", "p5b",
  ]);
  expect(session.members?.items.find((x) => x.id === "p5b")?.nickname).toBe("初-p5b");

  auto.members = twoPerPage("q", 6, "初");
  await selectGuild("B");
  await ensureMembers();
  for (let p = 2; p <= 6; p++) await loadMoreMembers();

  auto.members = twoPerPage("q", 6, "一刷", { 4: ["q5a", "q5b"] });
  await refreshMembers(true);
  expect(session.members?.page).toBe(6);
  expect(session.members?.items.map((x) => x.id)).toEqual([
    "q1a", "q1b", "q2a", "q2b", "q3a", "q3b", "q5a", "q5b", "q6a", "q6b",
  ]);

  auto.members = twoPerPage("q", 5, "二刷", { 4: ["q5a", "q5b"] });
  await refreshMembers(true);
  expect(session.members?.page).toBe(5);
  expect(session.members?.pageTotal).toBe(5);
  expect(session.members?.items.map((x) => x.id)).toEqual([
    "q1a", "q1b", "q2a", "q2b", "q3a", "q3b", "q5a", "q5b",
  ]);
});
