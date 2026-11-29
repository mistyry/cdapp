import { expect, test } from "bun:test";
import {
  ALL,
  KOOK_CHANNEL_PERM_GROUPS,
  PERM_NAMES,
  Perm,
  basePerms,
  bitOf,
  channelPerms,
  checkKookSelfLock,
  checkPerms,
  has,
  kookCategoryCaps,
  kookChannelCaps,
  kookChannelPermGroupsFor,
  kookGuildCaps,
  type GuildAccess,
} from "../perms";

const role = (id: number, permissions: number) => ({ id, name: "", color: 0, position: id, hoist: false, permissions });
const g = (p: Partial<GuildAccess>): GuildAccess => ({ guildId: "g", ownerId: "o", master: false, myRoles: [], roles: [role(0, Perm.VIEW | Perm.SEND)], ...p });

test("服务器主与管理员拥有全部权限", () => {
  expect(basePerms(g({ master: true }))).toBe(ALL);
  expect(basePerms(g({ myRoles: [5], roles: [role(0, 0), role(5, Perm.ADMIN)] }))).toBe(ALL);
  expect(channelPerms(g({ master: true }), "me", [{ roleId: 0, allow: 0, deny: Perm.VIEW }])).toBe(ALL);
});

test("基础权限为全体成员与本人角色的并集，未持有的角色不计", () => {
  const a = g({ myRoles: [5], roles: [role(0, Perm.VIEW), role(5, Perm.SEND), role(6, Perm.MANAGE_MESSAGES)] });
  expect(basePerms(a)).toBe(Perm.VIEW | Perm.SEND);
});

test("覆盖顺序：全体成员 → 本人角色（合并）→ 本人用户", () => {
  const a = g({ myRoles: [5, 6] });
  expect(has(channelPerms(a, "me", [{ roleId: 0, allow: 0, deny: Perm.VIEW }, { roleId: 5, allow: Perm.VIEW, deny: 0 }]), Perm.VIEW)).toBe(true);
  expect(has(channelPerms(a, "me", [{ roleId: 5, allow: 0, deny: Perm.SEND }, { roleId: 6, allow: Perm.SEND, deny: 0 }]), Perm.SEND)).toBe(true);
  expect(has(channelPerms(a, "me", [{ roleId: 0, allow: 0, deny: Perm.VIEW }, { roleId: 9, allow: Perm.VIEW, deny: 0 }]), Perm.VIEW)).toBe(false);
  const ow = [{ roleId: 5, allow: Perm.SEND, deny: 0 }];
  expect(has(channelPerms(a, "me", ow, [{ userId: "me", allow: 0, deny: Perm.SEND }]), Perm.SEND)).toBe(false);
  expect(has(channelPerms(a, "me", ow, [{ userId: "x", allow: 0, deny: Perm.SEND }]), Perm.SEND)).toBe(true);
});

test("高位权限不产生负数", () => {
  const p = channelPerms(g({ roles: [role(0, 2 ** 31 + Perm.VIEW)] }), "me", [{ roleId: 0, allow: 2 ** 30, deny: 0 }]);
  expect(p).toBeGreaterThan(0);
  expect(has(p, Perm.VIEW)).toBe(true);
});

test("checkPerms 逐层结果与 channelPerms 一致", () => {
  const a = g({ myRoles: [5], roles: [role(0, Perm.VIEW | Perm.SEND), role(5, Perm.UPLOAD)] });
  const ow = [{ roleId: 0, allow: 0, deny: Perm.SEND }, { roleId: 5, allow: Perm.SEND, deny: Perm.UPLOAD }];
  const uow = [{ userId: "me", allow: 0, deny: Perm.VIEW }];
  const r = checkPerms(a, "me", ow, uow);
  expect(r.perms).toBe(channelPerms(a, "me", ow, uow));
  expect(r.steps.map((s) => s.layer)).toEqual(["base", "everyone", "roles", "user"]);
  expect(r.steps[1].result & Perm.SEND).toBe(0);
  expect(r.steps[2].result & Perm.SEND).toBe(Perm.SEND);
  expect(r.bits.find((b) => b.bit === 11)!.granted).toBe(false);
  expect(r.bits.find((b) => b.bit === 12)).toEqual({ bit: 12, name: "发布消息", granted: true });
});

test("checkPerms 区分服务器主与管理员", () => {
  expect(checkPerms(g({ master: true }), "me").reason).toBe("master");
  const r = checkPerms(g({ myRoles: [5], roles: [role(0, 0), role(5, Perm.ADMIN)] }), "me");
  expect(r.all && r.reason === "admin").toBe(true);
  expect(r.bits.every((b) => b.granted)).toBe(true);
});

test("bit 28 至 32 具备官方名称且未命名高位仍列出", () => {
  expect(PERM_NAMES[28]).toBe("屏幕分享");
  expect(PERM_NAMES[29]).toBe("回复帖子");
  expect(PERM_NAMES[30]).toBe("开启录音");
  expect(PERM_NAMES[31]).toBe("发起组队");
  expect(PERM_NAMES[32]).toBe("玩小游戏");
  expect(Perm.LAUNCH_TEAM).toBe(2 ** 31);
  expect(Perm.MINI_GAME).toBe(2 ** 32);
  const r = checkPerms(g({ roles: [role(0, Perm.VIEW + Perm.REPLY_POST + Perm.LAUNCH_TEAM + Perm.MINI_GAME + bitOf(33))] }), "me");
  expect(r.bits.find((b) => b.bit === 29)).toEqual({ bit: 29, name: "回复帖子", granted: true });
  expect(r.bits.find((b) => b.bit === 31)).toEqual({ bit: 31, name: "发起组队", granted: true });
  expect(r.bits.find((b) => b.bit === 32)).toEqual({ bit: 32, name: "玩小游戏", granted: true });
  expect(r.bits.find((b) => b.bit === 33)).toEqual({ bit: 33, name: null, granted: true });
});

test("超过 32 位的权限位不被截断", () => {
  const hi = 2 ** 32;
  const a = g({ roles: [role(0, hi + Perm.VIEW)] });
  expect(channelPerms(a, "me")).toBe(hi + Perm.VIEW);
  expect(has(channelPerms(a, "me", [{ roleId: 0, allow: 0, deny: hi }]), hi)).toBe(false);
  expect(has(channelPerms(a, "me", [{ roleId: 0, allow: 2 ** 33, deny: 0 }]), 2 ** 33)).toBe(true);
  expect(checkPerms(a, "me").bits.find((b) => b.bit === 32)!.granted).toBe(true);
});

test("全部 53 位安全整数位运算与 checkPerms 逐位等价", () => {
  const b31 = bitOf(31);
  const b32 = bitOf(32);
  const b40 = bitOf(40);
  const b52 = bitOf(52);
  const cases = [
    {
      a: g({ myRoles: [2, 3], roles: [role(0, Perm.VIEW + b31 + b40), role(2, Perm.SEND + b52), role(3, b32)] }),
      ow: [
        { roleId: 0, allow: bitOf(35), deny: b31 + b40 + Perm.SEND },
        { roleId: 2, allow: b40 + Perm.UPLOAD, deny: b52 },
        { roleId: 3, allow: b52, deny: bitOf(35) },
      ],
      uow: [{ userId: "me", allow: Perm.SEND + bitOf(50), deny: b32 + Perm.UPLOAD }],
    },
    {
      a: g({ roles: [role(0, Number.MAX_SAFE_INTEGER - Perm.ADMIN)] }),
      ow: [{ roleId: 0, allow: 0, deny: b52 + b31 + Perm.VIEW }],
      uow: [{ userId: "me", allow: b52, deny: b40 }],
    },
    {
      a: g({ myRoles: [7], roles: [role(0, 0), role(7, Perm.ADMIN + b52)] }),
      ow: [{ roleId: 0, allow: 0, deny: b52 + Perm.VIEW }],
      uow: [{ userId: "me", allow: 0, deny: Perm.VIEW }],
    },
  ];
  for (const c of cases) {
    const fast = channelPerms(c.a, "me", c.ow, c.uow);
    const full = checkPerms(c.a, "me", c.ow, c.uow);
    expect(fast).toBe(full.perms);
    expect(channelPerms(c.a, "me", c.ow, c.uow)).toBe(full.perms);
    for (let b = 0; b < 53; b++) {
      const bit = bitOf(b);
      const expected = full.perms === ALL || (BigInt(full.perms) & (1n << BigInt(b))) !== 0n;
      expect(has(fast, bit)).toBe(expected);
    }
  }
  expect(has(b52 + Perm.VIEW, b52 + Perm.VIEW)).toBe(true);
  expect(has(b52 + Perm.VIEW, b52 + Perm.SEND)).toBe(false);
  expect(has(0, -1)).toBe(true);
});

test("KOOK MANAGE_CHANNELS 与 MANAGE_ROLES 严格分离，帖子频道区分发帖与回复", () => {
  const onlyChan = g({ myRoles: [5], roles: [role(0, Perm.VIEW), role(5, Perm.MANAGE_CHANNELS)] });
  expect(kookGuildCaps(onlyChan)).toMatchObject({ manageCategories: true, manageChannels: true, manageRoles: false, assignMemberRoles: false });
  expect(kookChannelCaps(onlyChan, "me", { id: "c1", type: "text" })).toMatchObject({
    canEdit: true,
    canDelete: true,
    canManagePermissions: false,
    canSort: true,
  });
  expect(kookCategoryCaps(onlyChan, "me", { id: "cat1" })).toMatchObject({
    canEdit: true,
    canDelete: true,
    canManagePermissions: false,
    canSort: true,
  });

  const onlyRole = g({ myRoles: [6], roles: [role(0, Perm.VIEW), role(6, Perm.MANAGE_ROLES)] });
  expect(kookGuildCaps(onlyRole)).toMatchObject({ manageCategories: false, manageChannels: false, manageRoles: true, assignMemberRoles: true });
  expect(kookChannelCaps(onlyRole, "me", { id: "c1", type: "text" })).toMatchObject({
    canEdit: false,
    canDelete: false,
    canManagePermissions: true,
    canSort: false,
  });
  expect(kookCategoryCaps(onlyRole, "me", { id: "cat1" })).toMatchObject({
    canEdit: false,
    canDelete: false,
    canManagePermissions: true,
    canSort: false,
  });
  expect(kookCategoryCaps(onlyChan, "me", { id: "_0", loose: true })).toMatchObject({
    canEdit: false,
    canDelete: false,
    canManagePermissions: false,
    canSort: false,
  });

  const replyOnly = g({ roles: [role(0, Perm.VIEW + Perm.REPLY_POST)] });
  expect(kookChannelCaps(replyOnly, "me", { id: "art1", type: "unknown", article: true })).toMatchObject({
    canView: true,
    canPostArticle: false,
    canReplyArticle: true,
    restrictedBadge: "readonly",
  });
  const postOnly = g({ roles: [role(0, Perm.VIEW + Perm.SEND)] });
  expect(kookChannelCaps(postOnly, "me", { id: "art2", type: "unknown", article: true })).toMatchObject({
    canView: true,
    canPostArticle: true,
    canReplyArticle: false,
    restrictedBadge: "none",
  });
});

test("KOOK canSort 遵守频道与分组显式拒绝且拒绝仅局部授予 MANAGE_CHANNELS 的排序", () => {
  const guildMgr = g({
    myRoles: [5],
    roles: [role(0, Perm.VIEW), role(5, Perm.MANAGE_CHANNELS)],
  });
  const deniedCh = {
    id: "c-denied",
    type: "text" as const,
    overwrites: [{ roleId: 5, allow: 0, deny: Perm.MANAGE_CHANNELS }],
  };
  const deniedCat = {
    id: "cat-denied",
    overwrites: [{ roleId: 5, allow: 0, deny: Perm.MANAGE_CHANNELS }],
  };
  expect(kookChannelCaps(guildMgr, "me", deniedCh)).toMatchObject({
    canEdit: false,
    canDelete: false,
    canSort: false,
  });
  expect(kookCategoryCaps(guildMgr, "me", deniedCat)).toMatchObject({
    canEdit: false,
    canDelete: false,
    canSort: false,
  });

  const localOnly = g({ myRoles: [5], roles: [role(0, Perm.VIEW), role(5, 0)] });
  const localCh = {
    id: "c-local",
    type: "text" as const,
    overwrites: [{ roleId: 5, allow: Perm.MANAGE_CHANNELS, deny: 0 }],
  };
  const localCat = {
    id: "cat-local",
    overwrites: [{ roleId: 5, allow: Perm.MANAGE_CHANNELS, deny: 0 }],
  };
  expect(kookChannelCaps(localOnly, "me", localCh)).toMatchObject({
    canEdit: true,
    canDelete: true,
    canSort: false,
  });
  expect(kookCategoryCaps(localOnly, "me", localCat)).toMatchObject({
    canEdit: true,
    canDelete: true,
    canSort: false,
  });
});

test("checkKookSelfLock 检测非服主非管理员自锁并排除服主与管理员", () => {
  const roleMgr = g({ myRoles: [5], roles: [role(0, Perm.VIEW), role(5, Perm.MANAGE_ROLES)] });
  expect(checkKookSelfLock(roleMgr, "me", [], [], { roleId: 5 }, 0, Perm.MANAGE_ROLES)).toBe(true);
  expect(checkKookSelfLock(roleMgr, "me", [], [], { roleId: 0 }, 0, Perm.MANAGE_ROLES)).toBe(true);
  expect(
    checkKookSelfLock(
      roleMgr,
      "me",
      [{ roleId: 5, allow: Perm.MANAGE_ROLES, deny: 0 }],
      [],
      { roleId: 0 },
      0,
      Perm.MANAGE_ROLES,
    ),
  ).toBe(false);
  expect(checkKookSelfLock(roleMgr, "me", [], [], { userId: "me" }, 0, Perm.MANAGE_ROLES)).toBe(true);
  expect(checkKookSelfLock(roleMgr, "me", [], [], { userId: "other" }, 0, Perm.MANAGE_ROLES)).toBe(false);
  expect(checkKookSelfLock(roleMgr, "me", [], [], { roleId: 5 }, Perm.MANAGE_ROLES, Perm.MANAGE_ROLES)).toBe(true);

  const channelOnlyMgr = g({ myRoles: [5], roles: [role(0, Perm.VIEW), role(5, 0)] });
  expect(
    checkKookSelfLock(
      channelOnlyMgr,
      "me",
      [{ roleId: 5, allow: Perm.MANAGE_ROLES, deny: 0 }],
      [],
      { roleId: 5 },
      0,
      0,
    ),
  ).toBe(true);
  expect(checkKookSelfLock(channelOnlyMgr, "me", [], [], { roleId: 5 }, 0, Perm.MANAGE_ROLES)).toBe(false);

  const master = g({ master: true });
  const admin = g({ myRoles: [5], roles: [role(0, 0), role(5, Perm.ADMIN)] });
  expect(checkKookSelfLock(master, "me", [], [], { userId: "me" }, 0, Perm.MANAGE_ROLES)).toBe(false);
  expect(checkKookSelfLock(admin, "me", [], [], { userId: "me" }, 0, Perm.MANAGE_ROLES)).toBe(false);
});

test("KOOK_CHANNEL_PERM_GROUPS 按频道类型过滤且对齐官方频道权限位", () => {
  const catBits = KOOK_CHANNEL_PERM_GROUPS.flatMap((grp) => grp.items.map((x) => x.bit));
  expect(new Set(catBits).size).toBe(catBits.length);
  expect(KOOK_CHANNEL_PERM_GROUPS.map((grp) => ({ key: grp.key, bits: grp.items.map((x) => x.bit) }))).toEqual([
    { key: "general", bits: [3, 5, 10, 11] },
    { key: "text", bits: [12, 13, 14, 17, 18] },
    { key: "article", bits: [29] },
    { key: "voice", bits: [15, 16, 20, 22, 23, 24, 25, 27, 28, 30, 31] },
  ]);
  for (const excluded of [19, 21, 32]) {
    expect(catBits.includes(excluded)).toBe(false);
  }

  const voiceGroups = kookChannelPermGroupsFor("voice");
  expect(voiceGroups.map((x) => x.key)).toEqual(["general", "text", "voice"]);
  const voiceItems = voiceGroups.flatMap((x) => x.items);
  expect(voiceItems.find((x) => x.bit === 20)?.disabledWhenAllow).toEqual([15]);
  expect(voiceItems.some((x) => x.bit === 29)).toBe(false);
  expect(voiceItems.some((x) => x.bit === 31)).toBe(true);
  expect(voiceItems.some((x) => x.bit === 32)).toBe(false);

  const articleGroups = kookChannelPermGroupsFor("article");
  expect(articleGroups.map((x) => x.key)).toEqual(["general", "text", "article"]);
  expect(articleGroups.flatMap((x) => x.items).some((x) => x.bit === 29)).toBe(true);
  expect(articleGroups.flatMap((x) => x.items).some((x) => x.bit === 15)).toBe(false);

  const textGroups = kookChannelPermGroupsFor("text");
  expect(textGroups.map((x) => x.key)).toEqual(["general", "text"]);
  expect(textGroups.flatMap((x) => x.items).map((x) => x.bit)).toEqual([3, 5, 10, 11, 12, 13, 14, 17, 18]);
});
