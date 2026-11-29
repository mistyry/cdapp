import { describe, expect, test } from "bun:test";
import {
  ALL,
  Perm,
  bitOf,
  kookChannelPermGroupsFor,
  type GuildAccess,
} from "../perms";
import {
  KOOK_SLOW_MODE_OPTIONS,
  checkKookRemoveSelfLock,
  checkKookSyncSelfLock,
  getPermTriState,
  isKookPermItemDisabled,
  orderKookPermDrafts,
  setPermTriState,
  validateKookPermChange,
} from "../../components/channel/kook/kookChannelMeta";
import {
  OOPZ_GAP_OPTIONS,
  ensureOwnerRole,
  oopzSortedRoles,
  ownerRoleIdOf,
  toggleOopzAccessControl,
  toggleOopzRole,
  validateOopzPassword,
  wouldOopzSelfLock,
} from "../../components/channel/oopz/oopzChannelMeta";

describe("KOOK 权限矩阵与慢速辅助", () => {
  test("慢速预设为 14 档毫秒枚举", () => {
    expect(KOOK_SLOW_MODE_OPTIONS.length).toBe(14);
    expect(KOOK_SLOW_MODE_OPTIONS[0].value).toBe(0);
    expect(KOOK_SLOW_MODE_OPTIONS[KOOK_SLOW_MODE_OPTIONS.length - 1].value).toBe(21_600_000);
  });

  test("三态读写支持高位 bit 32 且 allow/deny 互斥", () => {
    let bits = { allow: 0, deny: 0 };
    expect(getPermTriState(bits.allow, bits.deny, 32)).toBe("inherit");
    bits = setPermTriState(bits.allow, bits.deny, 32, "allow");
    expect(getPermTriState(bits.allow, bits.deny, 32)).toBe("allow");
    expect(bits.allow).toBe(bitOf(32));
    expect(bits.deny).toBe(0);

    bits = setPermTriState(bits.allow, bits.deny, 32, "deny");
    expect(getPermTriState(bits.allow, bits.deny, 32)).toBe("deny");
    expect(bits.allow).toBe(0);
    expect(bits.deny).toBe(bitOf(32));

    bits = setPermTriState(bits.allow, bits.deny, 32, "inherit");
    expect(getPermTriState(bits.allow, bits.deny, 32)).toBe("inherit");
    expect(bits).toEqual({ allow: 0, deny: 0 });
  });

  test("bit 15 允许时禁用 bit 20，非管理员无权修改自身缺失的权限位", () => {
    const voiceItems = kookChannelPermGroupsFor("voice").flatMap((g) => g.items);
    const passiveConnect = voiceItems.find((x) => x.bit === 20)!;
    const speak = voiceItems.find((x) => x.bit === 23)!;

    expect(isKookPermItemDisabled(passiveConnect, bitOf(15), 0, ALL)).toBe(true);
    expect(isKookPermItemDisabled(passiveConnect, 0, bitOf(15), ALL)).toBe(false);
    expect(isKookPermItemDisabled(passiveConnect, 0, 0, ALL)).toBe(false);

    const callerMask = Perm.VIEW | Perm.MANAGE_ROLES;
    expect(isKookPermItemDisabled(speak, 0, 0, callerMask)).toBe(true);
    expect(isKookPermItemDisabled(speak, 0, 0, callerMask | Perm.SPEAK)).toBe(false);
  });

  test("拒绝 MANAGE_ROLES 导致自身失权时阻断并返回单意错误", () => {
    const access: GuildAccess = {
      guildId: "g1",
      ownerId: "owner",
      master: false,
      myRoles: [10],
      roles: [
        { id: 0, name: "@全体成员", color: 0, position: 0, hoist: false, permissions: Perm.VIEW },
        { id: 10, name: "权限员", color: 0, position: 1, hoist: false, permissions: Perm.MANAGE_ROLES },
      ],
    };
    const err = validateKookPermChange(
      access,
      "u-me",
      [{ roleId: 0, allow: 0, deny: 0 }],
      [],
      { roleId: 10 },
      0,
      Perm.MANAGE_ROLES,
    );
    expect(err).toBe("不可移除自身权限管理");

    const ok = validateKookPermChange(
      access,
      "u-me",
      [{ roleId: 0, allow: 0, deny: 0 }],
      [],
      { roleId: 0 },
      0,
      Perm.SEND,
    );
    expect(ok).toBeNull();
  });

  test("checkKookRemoveSelfLock 检测移除对象导致失权或失看，服主与管理员豁免", () => {
    const channelOnlyMgr: GuildAccess = {
      guildId: "g1",
      ownerId: "owner",
      master: false,
      myRoles: [10],
      roles: [
        { id: 0, name: "@全体成员", color: 0, position: 0, hoist: false, permissions: Perm.VIEW },
        { id: 10, name: "成员", color: 0, position: 1, hoist: false, permissions: 0 },
      ],
    };
    expect(
      checkKookRemoveSelfLock(
        channelOnlyMgr,
        "u-me",
        [{ roleId: 0, allow: 0, deny: 0 }],
        [{ userId: "u-me", allow: Perm.MANAGE_ROLES, deny: 0 }],
        { userId: "u-me" },
      ),
    ).toBe(true);
    expect(
      checkKookRemoveSelfLock(
        channelOnlyMgr,
        "u-me",
        [{ roleId: 10, allow: Perm.MANAGE_ROLES, deny: 0 }],
        [{ userId: "u-me", allow: Perm.MANAGE_ROLES, deny: 0 }],
        { userId: "u-me" },
      ),
    ).toBe(false);

    const guildMgr: GuildAccess = {
      guildId: "g1",
      ownerId: "owner",
      master: false,
      myRoles: [10],
      roles: [
        { id: 0, name: "@全体成员", color: 0, position: 0, hoist: false, permissions: Perm.VIEW },
        { id: 10, name: "权限员", color: 0, position: 1, hoist: false, permissions: Perm.MANAGE_ROLES },
      ],
    };
    expect(
      checkKookRemoveSelfLock(
        guildMgr,
        "u-me",
        [{ roleId: 0, allow: 0, deny: Perm.VIEW }],
        [{ userId: "u-me", allow: Perm.VIEW, deny: 0 }],
        { userId: "u-me" },
      ),
    ).toBe(true);
    expect(
      checkKookRemoveSelfLock(
        guildMgr,
        "u-me",
        [{ roleId: 0, allow: 0, deny: Perm.VIEW }],
        [
          { userId: "u-me", allow: Perm.VIEW, deny: 0 },
          { userId: "u-other", allow: Perm.VIEW, deny: 0 },
        ],
        { userId: "u-other" },
      ),
    ).toBe(false);

    const master: GuildAccess = { ...channelOnlyMgr, master: true };
    expect(
      checkKookRemoveSelfLock(
        master,
        "u-me",
        [{ roleId: 0, allow: 0, deny: Perm.VIEW }],
        [{ userId: "u-me", allow: Perm.MANAGE_ROLES | Perm.VIEW, deny: 0 }],
        { userId: "u-me" },
      ),
    ).toBe(false);
  });

  test("checkKookSyncSelfLock 检测同步父分组后失去 MANAGE_ROLES，服主豁免", () => {
    const channelOnlyMgr: GuildAccess = {
      guildId: "g1",
      ownerId: "owner",
      master: false,
      myRoles: [10],
      roles: [
        { id: 0, name: "@全体成员", color: 0, position: 0, hoist: false, permissions: Perm.VIEW },
        { id: 10, name: "成员", color: 0, position: 1, hoist: false, permissions: 0 },
      ],
    };
    expect(checkKookSyncSelfLock(channelOnlyMgr, "u-me", [], [])).toBe(true);
    expect(
      checkKookSyncSelfLock(
        channelOnlyMgr,
        "u-me",
        [{ roleId: 10, allow: Perm.MANAGE_ROLES, deny: 0 }],
        [],
      ),
    ).toBe(false);
    expect(checkKookSyncSelfLock({ ...channelOnlyMgr, master: true }, "u-me", [], [])).toBe(false);
  });

  test("orderKookPermDrafts 先授后降安全排序，终态或每步均自锁时返回 null", () => {
    const guildMgr: GuildAccess = {
      guildId: "g1",
      ownerId: "owner",
      master: false,
      myRoles: [10],
      roles: [
        { id: 0, name: "@全体成员", color: 0, position: 0, hoist: false, permissions: Perm.VIEW },
        { id: 10, name: "权限员", color: 0, position: 1, hoist: false, permissions: Perm.MANAGE_ROLES },
      ],
    };
    const reordered = orderKookPermDrafts(
      guildMgr,
      "u-me",
      [{ roleId: 0, allow: 0, deny: 0 }, { roleId: 10, allow: 0, deny: 0 }],
      [],
      [
        { key: "r:0", target: { roleId: 0 }, allow: 0, deny: Perm.MANAGE_ROLES | Perm.VIEW },
        { key: "r:10", target: { roleId: 10 }, allow: Perm.MANAGE_ROLES | Perm.VIEW, deny: 0 },
      ],
    );
    expect(reordered?.map((x) => x.key)).toEqual(["r:10", "r:0"]);

    const transfer = orderKookPermDrafts(
      {
        ...guildMgr,
        roles: [
          { id: 0, name: "@全体成员", color: 0, position: 0, hoist: false, permissions: Perm.VIEW },
          { id: 10, name: "成员", color: 0, position: 1, hoist: false, permissions: 0 },
        ],
      },
      "u-me",
      [{ roleId: 10, allow: Perm.MANAGE_ROLES, deny: 0 }],
      [],
      [
        { key: "r:10", target: { roleId: 10 }, allow: 0, deny: 0 },
        { key: "u:u-me", target: { userId: "u-me" }, allow: Perm.MANAGE_ROLES, deny: 0 },
      ],
    );
    expect(transfer?.map((x) => x.key)).toEqual(["u:u-me", "r:10"]);

    const finalSelfLock = orderKookPermDrafts(
      guildMgr,
      "u-me",
      [{ roleId: 0, allow: 0, deny: 0 }],
      [],
      [{ key: "r:0", target: { roleId: 0 }, allow: 0, deny: Perm.MANAGE_ROLES }],
    );
    expect(finalSelfLock).toBeNull();

    const swapDeadlockAccess: GuildAccess = {
      guildId: "g1",
      ownerId: "owner",
      master: false,
      myRoles: [10, 11],
      roles: [
        { id: 0, name: "@全体成员", color: 0, position: 0, hoist: false, permissions: 0 },
        { id: 10, name: "甲", color: 0, position: 1, hoist: false, permissions: 0 },
        { id: 11, name: "乙", color: 0, position: 2, hoist: false, permissions: 0 },
      ],
    };
    const swapDeadlock = orderKookPermDrafts(
      swapDeadlockAccess,
      "u-me",
      [
        { roleId: 10, allow: Perm.MANAGE_ROLES, deny: 0 },
        { roleId: 11, allow: Perm.VIEW, deny: 0 },
      ],
      [],
      [
        { key: "r:10", target: { roleId: 10 }, allow: Perm.VIEW, deny: 0 },
        { key: "r:11", target: { roleId: 11 }, allow: Perm.MANAGE_ROLES, deny: 0 },
      ],
    );
    expect(swapDeadlock).toBeNull();

    const adminOrder = orderKookPermDrafts(
      { ...guildMgr, master: true },
      "u-me",
      [],
      [],
      [{ key: "r:0", target: { roleId: 0 }, allow: 0, deny: Perm.MANAGE_ROLES }],
    );
    expect(adminOrder?.map((x) => x.key)).toEqual(["r:0"]);
  });
});

describe("OOPZ 频道设置与白名单辅助", () => {
  test("间隔预设为 14 档秒级枚举", () => {
    expect(OOPZ_GAP_OPTIONS.length).toBe(14);
    expect(OOPZ_GAP_OPTIONS[0].value).toBe(0);
    expect(OOPZ_GAP_OPTIONS[OOPZ_GAP_OPTIONS.length - 1].value).toBe(21600);
  });

  test("域主身份组锁定勾选且不可取消", () => {
    const access: GuildAccess = {
      guildId: "a1",
      ownerId: "",
      master: false,
      myRoles: [101],
      ownerRoleId: 100,
      roles: [
        { id: 102, name: "全体成员", color: 0, position: 1, hoist: false, permissions: 0, kind: "everyone", rank: 1 },
        { id: 101, name: "管理员", color: 0, position: 10, hoist: true, permissions: 0, kind: "custom", rank: 10 },
        { id: 100, name: "域主", color: 0, position: 99, hoist: true, permissions: 0, kind: "owner", rank: 99 },
      ],
    };
    const ownerId = ownerRoleIdOf(access);
    expect(ownerId).toBe(100);
    expect(ensureOwnerRole([101, 101], ownerId)).toEqual([100, 101]);
    expect(toggleOopzRole([100, 101], 100, ownerId)).toEqual([100, 101]);
    expect(toggleOopzRole([100, 101], 101, ownerId)).toEqual([100]);
    expect(toggleOopzRole([100], 101, ownerId)).toEqual([100, 101]);

    expect(oopzSortedRoles(access.roles, false).map((r) => r.id)).toEqual([100, 101]);
    expect(oopzSortedRoles(access.roles, true).map((r) => r.id)).toEqual([100, 101, 102]);
  });

  test("非域主首次开启私密访问自动将自身加入成员白名单", () => {
    const nonMaster = toggleOopzAccessControl(true, [], ["u-other"], {
      isMaster: false,
      selfUid: "u-me",
      ownerRoleId: 100,
    });
    expect(nonMaster).toEqual({
      accessControlEnabled: true,
      accessibleRoles: [100],
      accessibleMembers: ["u-other", "u-me"],
      addedSelf: true,
    });

    const master = toggleOopzAccessControl(true, [], [], {
      isMaster: true,
      selfUid: "u-owner",
      ownerRoleId: 100,
    });
    expect(master).toEqual({
      accessControlEnabled: true,
      accessibleRoles: [100],
      accessibleMembers: [],
      addedSelf: false,
    });

    const off = toggleOopzAccessControl(false, [100], ["u-me"], {
      isMaster: false,
      selfUid: "u-me",
      ownerRoleId: 100,
    });
    expect(off.accessControlEnabled).toBe(false);
    expect(off.addedSelf).toBe(false);
  });

  test("语音频道密码校验仅接受 1 至 15 位数字", () => {
    expect(validateOopzPassword(false, "")).toBeNull();
    expect(validateOopzPassword(true, "1234")).toBeNull();
    expect(validateOopzPassword(true, "123456789012345")).toBeNull();
    expect(validateOopzPassword(true, "")).toBe("密码须为 1 至 15 位数字");
    expect(validateOopzPassword(true, "12ab")).toBe("密码须为 1 至 15 位数字");
    expect(validateOopzPassword(true, "1234567890123456")).toBe("密码须为 1 至 15 位数字");
  });

  test("wouldOopzSelfLock 拦截非域主移除自身最后访问路径，域主与关闭状态豁免", () => {
    const admin: GuildAccess = {
      guildId: "a1",
      ownerId: "",
      master: false,
      myRoles: [101],
      everyoneRoleId: 102,
      ownerRoleId: 100,
      roles: [
        { id: 100, name: "域主", color: 0, position: 99, hoist: true, permissions: 0, kind: "owner", rank: 99 },
        { id: 101, name: "管理员", color: 0, position: 10, hoist: true, permissions: 0, kind: "custom", rank: 10 },
        { id: 102, name: "全体成员", color: 0, position: 1, hoist: false, permissions: 0, kind: "everyone", rank: 1 },
      ],
    };
    expect(wouldOopzSelfLock(admin, "u-me", true, [100], [])).toBe(true);
    expect(wouldOopzSelfLock(admin, "u-me", true, [100], ["u-other"])).toBe(true);
    expect(wouldOopzSelfLock(admin, "u-me", true, [100], ["u-me"])).toBe(false);
    expect(wouldOopzSelfLock(admin, "u-me", true, [100, 101], [])).toBe(false);
    expect(wouldOopzSelfLock(admin, "u-me", true, [100, 102], [])).toBe(false);
    expect(wouldOopzSelfLock(admin, "u-me", false, [100], [])).toBe(false);
    expect(wouldOopzSelfLock({ ...admin, master: true }, "u-owner", true, [100], [])).toBe(false);
  });
});
