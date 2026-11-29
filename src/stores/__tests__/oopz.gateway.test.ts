import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  auto,
  calls,
  flush,
  installSessionMocks,
  mem,
  mpage,
  resetOopzSession,
} from "./helpers/sessionFixture";

installSessionMocks();

const {
  enter,
  setOopzSession,
  enterWorkspace,
  selectGuild,
  selectChannel,
  logout,
  onEvent,
  toGroups,
  groupById,
  categoryById,
  guildCapsOf,
  channelCapsIn,
  channelCapsOf,
  categoryCapsIn,
  canManageAnyChannel,
  visibleIn,
  readableIn,
  voiceBlockIn,
  sendBlock,
  canDelete,
  canReact,
  ensureMembers,
} = await import("../session");
const { OopzPrivilege, Perm } = await import("../../lib/perms");
const { modPerms, moveTargets } = await import("../moderation");
const { ui } = await import("../ui");

const KOOK_PERMS = Perm.VIEW | Perm.SEND | Perm.REACT | Perm.VOICE_CONNECT;

const BASE_OA = {
  accessEnabled: false,
  textControlEnabled: false,
  textRoles: [] as number[],
  voiceControlEnabled: false,
  voiceRoles: [] as number[],
  articleControlEnabled: false,
  articleRoles: [] as number[],
  textGapSecond: 0,
  articleGapSecond: 0,
  commentGapSecond: 0,
};

beforeAll(() => installSessionMocks());
beforeEach(() => resetOopzSession(logout, KOOK_PERMS));

function oopzSys(type: string, body: Record<string, unknown>, targetId = "og1") {
  onEvent({
    platform: "oopz",
    type: "SYS_MSG",
    target_id: targetId,
    content: { type, body },
  });
}

test("OOPZ 11 类域管理网关事件按语义触发 reloadChannels、loadAccess 与 invalidateMembers", async () => {
  auto.members = () => mpage([mem("u1", true)]);
  setOopzSession({ uid: "o1", pid: "1001", name: "我自己", avatar: "" });
  await enterWorkspace();
  await selectGuild("og1");
  await ensureMembers();

  const channelOnlyTypes = [
    "oopz_group_create",
    "oopz_group_change",
    "oopz_group_delete",
    "oopz_group_drag",
    "oopz_channel_drag",
    "oopz_channel_delete",
  ];
  for (const t of channelOnlyTypes) {
    calls.length = 0;
    oopzSys(t, { area: "og1" });
    await flush();
    expect(calls.filter((c) => c.cmd === "channels" && c.args.guildId === "og1").length).toBe(1);
    expect(calls.some((c) => c.cmd === "guild_access")).toBe(false);
    expect(calls.some((c) => c.cmd === "members")).toBe(false);
  }

  calls.length = 0;
  oopzSys("oopz_channel_create", { area: "og1", channel: "oc1", secret: false });
  await flush();
  expect(calls.filter((c) => c.cmd === "channels").length).toBe(1);
  expect(calls.some((c) => c.cmd === "guild_access")).toBe(false);

  calls.length = 0;
  oopzSys("oopz_channel_create", { area: "og1", channel: "oc2", secret: true });
  await flush();
  expect(calls.filter((c) => c.cmd === "channels").length).toBe(1);
  expect(calls.filter((c) => c.cmd === "guild_access" && c.args.guildId === "og1").length).toBe(1);

  calls.length = 0;
  oopzSys("oopz_channel_create", { area: "og1", channel: "oc3", accessControlEnabled: true });
  await flush();
  expect(calls.filter((c) => c.cmd === "channels").length).toBe(1);
  expect(calls.filter((c) => c.cmd === "guild_access" && c.args.guildId === "og1").length).toBe(1);

  calls.length = 0;
  oopzSys("oopz_channel_setting_changed", { channel: "ot1" }, "og1");
  await flush();
  expect(calls.filter((c) => c.cmd === "channels" && c.args.guildId === "og1").length).toBe(1);
  expect(calls.filter((c) => c.cmd === "guild_access" && c.args.guildId === "og1").length).toBe(1);

  for (const t of ["oopz_role_changed", "oopz_role_order_changed", "oopz_privilege_changed"]) {
    calls.length = 0;
    oopzSys(t, { area: "" }, "og1");
    await flush();
    expect(calls.filter((c) => c.cmd === "guild_access" && c.args.guildId === "og1").length).toBe(1);
    expect(calls.filter((c) => c.cmd === "members" && c.args.guildId === "og1").length).toBe(1);
    expect(calls.some((c) => c.cmd === "channels")).toBe(false);
  }

  calls.length = 0;
  oopzSys("oopz_role_changed", { area: "unknown-area" }, "unknown-area");
  oopzSys("oopz_group_create", { area: "unknown-area" }, "unknown-area");
  await flush();
  expect(calls).toEqual([]);
});

test("OOPZ 频道权限、私密变更踢离、只读发言、撤回与语音调度全部基于原生数据结构", async () => {
  auto.channels = () => [
    { id: "grp1", name: "测试分组", kind: "category", rawType: 0, parentId: null, level: 0, limit: 0 },
    { id: "ot-pub", name: "公开厅", kind: "text", rawType: 1, parentId: "grp1", level: 0, limit: 0, oopzAccess: { ...BASE_OA } },
    {
      id: "ot-ro",
      name: "公告厅",
      kind: "text",
      rawType: 1,
      parentId: "grp1",
      level: 1,
      limit: 0,
      oopzAccess: { ...BASE_OA, textControlEnabled: true, textRoles: [100] },
    },
    {
      id: "ot-priv",
      name: "私密厅",
      kind: "text",
      rawType: 1,
      parentId: "grp1",
      level: 2,
      limit: 0,
      secret: true,
      oopzAccess: { ...BASE_OA, accessEnabled: true },
    },
    { id: "ov-open", name: "开放语音", kind: "voice", rawType: 2, parentId: "grp1", level: 3, limit: 10, oopzAccess: { ...BASE_OA } },
    {
      id: "ov-priv",
      name: "私密语音",
      kind: "voice",
      rawType: 2,
      parentId: "grp1",
      level: 4,
      limit: 10,
      secret: true,
      oopzAccess: { ...BASE_OA, accessEnabled: true },
    },
    {
      id: "ov-pw",
      name: "密码语音",
      kind: "voice",
      rawType: 2,
      parentId: "grp1",
      level: 5,
      limit: 10,
      secret: true,
      hasPassword: true,
      oopzAccess: { ...BASE_OA, accessEnabled: true },
    },
  ];
  auto.guild_access = () => ({
    guildId: "og1",
    ownerId: "",
    master: false,
    myRoles: [101, 102],
    roles: [
      { id: 100, name: "域主", color: 0, position: 99999, hoist: true, permissions: 0, kind: "owner", rank: 99999 },
      { id: 101, name: "管理员", color: 0, position: 99, hoist: true, permissions: 0, kind: "custom", rank: 99 },
      { id: 102, name: "全体成员", color: 0, position: 1, hoist: false, permissions: 0, kind: "everyone", rank: 1 },
    ],
    privateChannels: ["ot-priv"],
    everyoneRoleId: 102,
    ownerRoleId: 100,
    privilegeKeys: [OopzPrivilege.MOVE_MEMBER, OopzPrivilege.DISABLE_VOICE, OopzPrivilege.RECALL_MESSAGE],
    systemGroupId: "sys-1",
  });

  setOopzSession({ uid: "o1", pid: "1001", name: "我自己", avatar: "" });
  await enterWorkspace();
  await selectGuild("og1");

  const grp = groupById("og1", "grp1");
  expect(grp?.name).toBe("测试分组");
  expect(categoryById("grp1")).toEqual({ guildId: "og1", group: grp! });
  expect(canManageAnyChannel("og1")).toBe(false);
  expect(guildCapsOf("og1")).toMatchObject({
    manageCategories: false,
    manageChannels: false,
    moveVoice: true,
    voiceMute: true,
    voiceDeafen: false,
  });

  const otPriv = grp!.channels.find((c) => c.id === "ot-priv")!;
  const ovPriv = grp!.channels.find((c) => c.id === "ov-priv")!;
  const ovPw = grp!.channels.find((c) => c.id === "ov-pw")!;
  expect(visibleIn("og1", "oopz", ovPriv)).toBe(true);
  expect(readableIn("og1", "oopz", ovPriv)).toBe(false);
  expect(voiceBlockIn("og1", "oopz", ovPriv)).toBeNull();
  expect(voiceBlockIn("og1", "oopz", ovPw)).toBeNull();
  expect(readableIn("og1", "oopz", otPriv)).toBe(true);
  expect(channelCapsIn("og1", "oopz", otPriv)?.canView).toBe(true);
  expect(channelCapsOf("ot-ro")?.canSend).toBe(false);
  expect(sendBlock({ kind: "channel", guildId: "og1", channelId: "ot-ro" })).toBe("denied");
  expect(sendBlock({ kind: "channel", guildId: "og1", channelId: "ot-pub" })).toBeNull();
  expect(canReact("ot-pub")).toBe(true);
  expect(canDelete("ot-pub", { id: "m1", author: "other", createAt: 1, time: "", short: "", type: 1, content: "x" })).toBe(true);
  expect(modPerms("ov-open")).toEqual({ voiceManage: true, mute: true, deafen: false, kick: false, ban: false });
  expect(moveTargets("ov-open").map((c) => c.id)).toEqual(["ov-pw"]);

  await selectChannel("ot-priv");
  expect(ui.target).toEqual({ kind: "channel", guildId: "og1", channelId: "ot-priv" });

  auto.guild_access = () => ({
    guildId: "og1",
    ownerId: "",
    master: false,
    myRoles: [101, 102],
    roles: [
      { id: 102, name: "全体成员", color: 0, position: 1, hoist: false, permissions: 0, kind: "everyone", rank: 1 },
    ],
    privateChannels: [],
    everyoneRoleId: 102,
    privilegeKeys: [],
    systemGroupId: "sys-1",
  });
  oopzSys("oopz_channel_setting_changed", { area: "og1", channel: "ot-priv" });
  await flush();
  await flush();
  expect(ui.target).toEqual({ kind: "channel", guildId: "og1", channelId: "ot-pub" });
  expect(canDelete("ot-pub", { id: "m1", author: "other", createAt: 1, time: "", short: "", type: 1, content: "x" })).toBe(false);
});

test("toGroups 保留空分组与完整频道元数据，canManageAnyChannel 支持 KOOK 频道级覆写", async () => {
  const groups = toGroups([
    {
      id: "cat-empty",
      name: "空分组",
      kind: "category",
      rawType: 0,
      parentId: null,
      level: 1,
      limit: 0,
      overwrites: [{ roleId: 0, allow: 0, deny: Perm.VIEW }],
      userOverwrites: [{ userId: "k1", allow: Perm.MANAGE_ROLES, deny: 0 }],
      permissionSync: false,
      isPrivate: true,
    },
    {
      id: "ch-meta",
      name: "详情频道",
      kind: "text",
      rawType: 1,
      parentId: null,
      level: 2,
      limit: 0,
      topic: "频道简介",
      slowMode: 5000,
      slowModeReply: 10000,
      voiceQuality: "3",
      defaultLayout: 2,
      sortOrder: 1,
      isPrivate: true,
    },
  ]);
  expect(groups[0]).toMatchObject({
    id: "_0",
    loose: true,
  });
  expect(groups[0]?.channels[0]).toMatchObject({
    id: "ch-meta",
    parentId: null,
    level: 2,
    topic: "频道简介",
    slowMode: 5000,
    slowModeReply: 10000,
    voiceQuality: "3",
    defaultLayout: 2,
    sortOrder: 1,
    isPrivate: true,
  });
  expect(groups[1]).toMatchObject({
    id: "cat-empty",
    name: "空分组",
    level: 1,
    isPrivate: true,
    channels: [],
  });
  expect(groups[1]?.overwrites).toEqual([{ roleId: 0, allow: 0, deny: Perm.VIEW }]);

  auto.me = () => ({ id: "k1", username: "kooker" });
  auto.channels = ({ guildId }) =>
    guildId === "kg1"
      ? [
          {
            id: "cat-1",
            name: "分组",
            kind: "category",
            rawType: 0,
            parentId: null,
            level: 0,
            limit: 0,
            overwrites: [],
            userOverwrites: [{ userId: "k1", allow: Perm.MANAGE_ROLES, deny: 0 }],
          },
          { id: "kt1", name: "综合", kind: "text", rawType: 1, parentId: "cat-1", level: 0, limit: 0 },
        ]
      : [];
  await enter({ id: "k1", username: "kooker" });
  await selectGuild("kg1");
  expect(guildCapsOf("kg1")?.manageChannels).toBe(false);
  expect(categoryCapsIn("kg1", "kook", groupById("kg1", "cat-1")!)?.canManagePermissions).toBe(true);
  expect(canManageAnyChannel("kg1")).toBe(true);
});
