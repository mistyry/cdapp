import { beforeAll, beforeEach, expect, test } from "bun:test";
import type { MemberDto } from "../../lib/api";
import type { Role } from "../../lib/perms";
import type { MemberList } from "../types";
import { groupMembers, isMobileOs, sortKookMembers } from "../session/memberGroups";
import {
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
  session,
  setSession,
  selectGuild,
  selectChannel,
  logout,
  onEvent,
  ensureMembers,
  loadMoreMembers,
  refreshMembers,
} = await import("../session");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const sysTo = (target: string, type: string, body: unknown) =>
  onEvent({
    type: "SYS_MSG",
    channelType: "GROUP",
    toUserId: target,
    msgId: `${type}-${Math.random()}`,
    content: JSON.stringify({ type, body }),
  });

const role = (id: number, name: string, position: number, hoist = true): Role => ({
  id,
  name,
  color: 0,
  position,
  hoist,
  permissions: 0,
});

const makeList = (
  items: MemberDto[],
  extra: Partial<MemberList> = {},
): MemberList => ({
  key: "A/A-t1",
  guildId: "A",
  channelId: "A-t1",
  items,
  page: 1,
  pageTotal: 1,
  total: items.length,
  online: items.filter((m) => m.online).length,
  offline: items.filter((m) => !m.online).length,
  loading: false,
  failed: false,
  ...extra,
});

test("isMobileOs 准确识别移动平台并忽略空白与大小写", () => {
  expect(isMobileOs("iOS")).toBe(true);
  expect(isMobileOs("Android")).toBe(true);
  expect(isMobileOs("  ipad ")).toBe(true);
  expect(isMobileOs("iphone")).toBe(true);
  expect(isMobileOs("mobile")).toBe(true);
  expect(isMobileOs("Websocket")).toBe(false);
  expect(isMobileOs("Windows")).toBe(false);
  expect(isMobileOs("")).toBe(false);
  expect(isMobileOs(undefined)).toBe(false);
});

test("KOOK 分组按服务端 hoist 顺序排列，在线组扣减已加载 hoist 人数，离线一律归离线组", () => {
  const items: MemberDto[] = [
    { ...mem("1", true), hoistRoleId: 10, hoistRoleName: "老资历", mobileOnline: true },
    { ...mem("2", true), hoistRoleId: 20, hoistRoleName: "氦能部" },
    { ...mem("3", true), hoistRoleId: 20, hoistRoleName: "氦能部" },
    { ...mem("4", true) },
    { ...mem("5", false), hoistRoleId: 10, hoistRoleName: "老资历", mobileOnline: true },
  ];
  const groups = groupMembers(
    makeList(items, { total: 82, online: 12, offline: 70 }),
    [role(10, "老资历", 1), role(20, "氦能部", 4)],
  );
  expect(groups.map((g) => [g.key, g.title, g.count, g.items.map((x) => x.id)])).toEqual([
    ["hoist:10", "老资历", 1, ["1"]],
    ["hoist:20", "氦能部", 2, ["2", "3"]],
    ["online", "在线", 9, ["4"]],
    ["offline", "离线", 70, ["5"]],
  ]);
});

test("OOPZ 严格按成员首次出现 roleStatus 顺序建组而非无序 roleCount，名称优先取 accessRoles 且绝不暴露数字 roleId", () => {
  const items: MemberDto[] = [
    { ...mem("u1", true), hoistRoleId: 4040715, hoistRoleName: "" },
    { ...mem("u2", true), hoistRoleId: 4040650, hoistRoleName: "" },
    { ...mem("u3", true), hoistRoleId: 4040696, hoistRoleName: "" },
    { ...mem("u4", true) },
    { ...mem("u5", false) },
  ];
  const groupCounts = {
    "4040650": 19,
    "4040696": 1,
    "4040715": 1,
    online: 67,
    offline: 377,
  };
  const list = makeList(items, { total: 465, online: 88, offline: 377, groupCounts });

  const loadingGroups = groupMembers(list, undefined);
  expect(loadingGroups.map((g) => [g.key, g.title, g.count])).toEqual([
    ["hoist:4040715", "", 1],
    ["hoist:4040650", "", 19],
    ["hoist:4040696", "", 1],
    ["online", "在线", 67],
    ["offline", "离线", 377],
  ]);

  const failedGroups = groupMembers(list, []);
  expect(failedGroups.filter((g) => g.kind === "hoist").map((g) => g.title)).toEqual(["", "", ""]);

  const missingRoleGroups = groupMembers(list, [
    role(4040715, "域主", 99999),
    role(4040650, "高级管理员", 99),
  ]);
  expect(missingRoleGroups.map((g) => [g.key, g.title, g.count])).toEqual([
    ["hoist:4040715", "域主", 1],
    ["hoist:4040650", "高级管理员", 19],
    ["hoist:4040696", "", 1],
    ["online", "在线", 67],
    ["offline", "离线", 377],
  ]);

  const snapshotItems: MemberDto[] = [
    { ...mem("k1", true), hoistRoleId: 10, hoistRoleName: "旧角色名" },
    { ...mem("k2", true), hoistRoleId: 20, hoistRoleName: "仅快照名" },
  ];
  const renamed = groupMembers(makeList(snapshotItems), [role(10, "新角色名", 1)]);
  expect(renamed.map((g) => [g.key, g.title])).toEqual([
    ["hoist:10", "新角色名"],
    ["hoist:20", "仅快照名"],
  ]);
});

test("sortKookMembers 按 role.position ASC 排 hoist 组，普通在线其次，离线置底", () => {
  const roles = [role(10, "高", 1), role(20, "中", 2), role(30, "低", 3)];
  const raw: MemberDto[] = [
    { ...mem("off", false) },
    { ...mem("plain", true) },
    { ...mem("r30a", true), hoistRoleId: 30, hoistRoleName: "低" },
    { ...mem("r10", true), hoistRoleId: 10, hoistRoleName: "高" },
    { ...mem("r20", true), hoistRoleId: 20, hoistRoleName: "中" },
    { ...mem("r30b", true), hoistRoleId: 30, hoistRoleName: "低" },
  ];
  expect(sortKookMembers(raw, roles).map((m) => m.id)).toEqual([
    "r10",
    "r20",
    "r30a",
    "r30b",
    "plain",
    "off",
  ]);
});

test("resolveHoistRole 与 sortKookMembers 优先按统一 role.rank 降序排序并忽略 everyone", async () => {
  const { resolveHoistRole } = await import("../session/memberGroups");
  const rankedRoles: Role[] = [
    { id: 100, name: "域主", color: 0, position: 99999, hoist: true, permissions: 0, kind: "owner", rank: 99999 },
    { id: 200, name: "管理员", color: 0, position: 99, hoist: true, permissions: 0, kind: "custom", rank: 99 },
    { id: 300, name: "全体成员", color: 0, position: 1, hoist: true, permissions: 0, kind: "everyone", rank: 1 },
  ];
  expect(resolveHoistRole([300, 200, 100], rankedRoles)).toEqual({ hoistRoleId: 100, hoistRoleName: "域主" });
  expect(resolveHoistRole([300], rankedRoles)).toEqual({ hoistRoleId: undefined, hoistRoleName: undefined });

  const items: MemberDto[] = [
    { ...mem("m200", true), hoistRoleId: 200, hoistRoleName: "管理员" },
    { ...mem("m100", true), hoistRoleId: 100, hoistRoleName: "域主" },
  ];
  expect(sortKookMembers(items, rankedRoles).map((m) => m.id)).toEqual(["m100", "m200"]);

  const kookRanked: Role[] = [
    { id: 10, name: "高", color: 0, position: 1, hoist: true, permissions: 0, kind: "custom", rank: -1 },
    { id: 20, name: "低", color: 0, position: 5, hoist: true, permissions: 0, kind: "custom", rank: -5 },
  ];
  expect(resolveHoistRole([20, 10], kookRanked)).toEqual({ hoistRoleId: 10, hoistRoleName: "高" });
});

test("跨页翻页推导一致在线数、preserveTail 清理消失的头页分组键且空页不覆写已有计数", async () => {
  auto.members = ({ page }) => {
    if (page === 1) {
      return {
        ...mpage(
          [
            { ...mem("1", true), hoistRoleId: 100 },
            { ...mem("1b", true), hoistRoleId: 200 },
          ],
          1,
          6,
          69,
          396,
        ),
        groupCounts: { "100": 1, "200": 1, online: 67 },
      };
    }
    if (page <= 4) {
      return {
        ...mpage([mem(String(page), true)], page, 6, 67, 398),
        groupCounts: { online: 67 },
      };
    }
    return {
      ...mpage([mem(String(page), false)], page, 6, 88, 377),
      groupCounts: { offline: 377 },
    };
  };
  await selectGuild("A");
  await ensureMembers();
  expect(session.members?.groupCounts).toEqual({ "100": 1, "200": 1, online: 67 });
  expect([session.members?.online, session.members?.offline]).toEqual([69, 396]);

  await loadMoreMembers();
  expect(session.members?.groupCounts).toEqual({ "100": 1, "200": 1, online: 67 });
  expect([session.members?.online, session.members?.offline]).toEqual([69, 396]);

  for (let p = 3; p <= 6; p++) await loadMoreMembers();
  expect(session.members?.groupCounts).toEqual({ "100": 1, "200": 1, online: 67, offline: 377 });
  expect([session.members?.online, session.members?.offline]).toEqual([88, 377]);

  auto.members = ({ page }) => ({
    ...mpage([{ ...mem(String(page), true), ...(page === 1 ? { hoistRoleId: 100 } : {}) }], page, 6, 88, 377),
    groupCounts: page === 1 ? { "100": 2, online: 68 } : { online: 68 },
  });
  await refreshMembers(true);
  expect(session.members?.groupCounts).toEqual({ "100": 2, online: 68, offline: 377 });
  expect([session.members?.online, session.members?.offline]).toEqual([88, 377]);

  auto.members = ({ page }) => ({ ...mpage([], page, 7, 0, 465), groupCounts: undefined });
  setSession("members", "pageTotal", 7);
  await loadMoreMembers();
  expect(session.members?.groupCounts).toEqual({ "100": 2, online: 68, offline: 377 });
  expect([session.members?.total, session.members?.online, session.members?.offline]).toEqual([465, 88, 377]);
});

test("切换频道立即清空旧 groupCounts，请求挂起或失败均不残留", async () => {
  auto.members = () => ({
    ...mpage([{ ...mem("1", true), hoistRoleId: 100 }], 1, 1, 10, 20),
    groupCounts: { "100": 1, online: 9, offline: 20 },
  });
  await selectGuild("A");
  await ensureMembers();
  expect(session.members?.groupCounts).toEqual({ "100": 1, online: 9, offline: 20 });

  hold.add("members");
  await selectChannel("A-t2");
  const pending = ensureMembers();
  expect(session.members?.groupCounts).toBeUndefined();
  release("members", Promise.reject("network"));
  await pending;
  hold.delete("members");
  expect(session.members?.failed).toBe(true);
  expect(session.members?.groupCounts).toBeUndefined();
});

test("updated_user_list 省略 hoist_info 且 accessRoles 为空时仅在角色仍存在时保留 hoistRoleId", async () => {
  auto.members = () =>
    mpage([{ ...mem("1", true), hoistRoleId: 10, hoistRoleName: "老资历", roles: [10] }], 1, 1, 1, 0);
  setSession("gateway", "online");
  await selectGuild("A");
  await ensureMembers();
  setSession("access", "A", { status: "loading", data: undefined });

  sysTo("A", "updated_user_list", {
    channel_id: "A-t1",
    start: 0,
    type: 2,
    user_list_data: { data: [{ id: 1, online: true, roles: [10, 30] }] },
  });
  expect(session.members?.items[0].hoistRoleId).toBe(10);
  expect(session.members?.items[0].hoistRoleName).toBe("老资历");

  sysTo("A", "updated_user_list", {
    channel_id: "A-t1",
    start: 0,
    type: 2,
    user_list_data: { data: [{ id: 1, online: true, roles: [30] }] },
  });
  expect(session.members?.items[0].hoistRoleId).toBeUndefined();
  expect(session.members?.items[0].hoistRoleName).toBeUndefined();
});

test("updated_user_list 与 user_state_change 同步 os、hoist_info、重排及 is_refresh 静默刷新", async () => {
  auto.guild_access = ({ guildId }) =>
    access(guildId, {
      roles: [role(10, "老资历", 1), role(20, "氦能部", 4)],
    });
  auto.members = () =>
    mpage(
      [
        { ...mem("1", true), hoistRoleId: 20, hoistRoleName: "氦能部", roles: [20] },
        { ...mem("2", true), roles: [] },
        { ...mem("3", false), roles: [10] },
      ],
      1,
      1,
      2,
      1,
    );
  setSession("gateway", "online");
  await selectGuild("A");
  await ensureMembers();

  sysTo("A", "updated_user_list", {
    channel_id: "A-t1",
    start: 0,
    type: 2,
    user_list_data: {
      data: [
        { id: 3, online: true, os: "iOS", hoist_info: { role_id: 10, name: "老资历", color: 1 } },
        { id: 2, online: true, os: "Android", hoist_info: null },
      ],
    },
  });
  expect(session.members?.items.map((m) => m.id)).toEqual(["3", "1", "2"]);
  expect(session.members?.items[0].mobileOnline).toBe(true);
  expect(session.members?.items[0].hoistRoleId).toBe(10);
  expect(session.members?.items[2].mobileOnline).toBe(true);
  expect([session.members?.online, session.members?.offline]).toEqual([3, 0]);

  sysTo("A", "user_state_change", { user_id: 3, online: false, os: "iOS" });
  expect(session.members?.items.map((m) => m.id)).toEqual(["1", "2", "3"]);
  const u3 = session.members?.items.find((m) => m.id === "3");
  expect(u3?.online).toBe(false);
  expect(u3?.mobileOnline).toBe(false);
  expect(u3?.hoistRoleId).toBeUndefined();
  expect([session.members?.online, session.members?.offline]).toEqual([2, 1]);

  sysTo("A", "user_state_change", { user_id: 3, online: true, os: "Android" });
  expect(session.members?.items.map((m) => m.id)).toEqual(["3", "1", "2"]);
  expect(session.members?.items[0].mobileOnline).toBe(true);
  expect(session.members?.items[0].hoistRoleId).toBe(10);
  expect(session.members?.items[0].hoistRoleName).toBe("老资历");

  const before = calls.filter((c) => c.cmd === "members").length;
  sysTo("A", "updated_user_list", { channel_id: "A-t1", is_refresh: true });
  await flush();
  expect(calls.filter((c) => c.cmd === "members").length).toBe(before + 1);
});
