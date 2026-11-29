import { expect, test } from "bun:test";
import {
  ALL_OOPZ_PRIVILEGE_KEYS,
  OopzPrivilege,
  categoryCaps,
  channelCaps,
  guildCaps,
  hasOopzPrivilege,
  oopzCategoryCaps,
  oopzChannelCaps,
  oopzGuildCaps,
  type ChannelPermNode,
  type GuildAccess,
  type OopzChannelAccess,
} from "../perms";

const BASE_OA: OopzChannelAccess = {
  accessEnabled: false,
  textControlEnabled: false,
  textRoles: [],
  voiceControlEnabled: false,
  voiceRoles: [],
  articleControlEnabled: false,
  articleRoles: [],
  textGapSecond: 0,
  articleGapSecond: 0,
  commentGapSecond: 0,
};

function makeAccess(p: Partial<GuildAccess> = {}): GuildAccess {
  return {
    guildId: "area-1",
    ownerId: "",
    master: false,
    myRoles: [101, 102],
    roles: [
      { id: 100, name: "域主", color: 0, position: 99999, hoist: true, permissions: 0, kind: "owner", rank: 99999 },
      { id: 101, name: "高级管理员", color: 0, position: 99, hoist: true, permissions: 0, kind: "custom", rank: 99 },
      { id: 102, name: "全体成员", color: 0, position: 1, hoist: false, permissions: 0, kind: "everyone", rank: 1 },
    ],
    privateChannels: [],
    everyoneRoleId: 102,
    ownerRoleId: 100,
    privilegeKeys: [],
    systemGroupId: "sys-1",
    ...p,
  };
}

function makeChan(
  id: string,
  type: ChannelPermNode["type"],
  oa: Partial<OopzChannelAccess> = {},
  extra: Partial<ChannelPermNode> = {},
): ChannelPermNode {
  const oopzAccess = { ...BASE_OA, ...oa };
  return {
    id,
    type,
    secret: oopzAccess.accessEnabled || Boolean(extra.password),
    oopzAccess,
    ...extra,
  };
}

test("OOPZ 16 项权限键完整且高级管理员不绕过私密、角色发言控制与角色定义 CRUD", () => {
  expect(ALL_OOPZ_PRIVILEGE_KEYS.length).toBe(16);
  const admin = makeAccess({ privilegeKeys: [...ALL_OOPZ_PRIVILEGE_KEYS] });
  for (const key of ALL_OOPZ_PRIVILEGE_KEYS) {
    expect(hasOopzPrivilege(admin, key)).toBe(true);
  }
  expect(oopzGuildCaps(admin)).toEqual({
    manageCategories: true,
    manageChannels: true,
    manageRoles: false,
    assignMemberRoles: true,
    kickMembers: true,
    banMembers: true,
    moveVoice: true,
    voiceMute: true,
    voiceDeafen: false,
  });

  const privText = makeChan("ch-priv", "text", {
    accessEnabled: true,
    textControlEnabled: true,
    textRoles: [100],
  });
  expect(oopzChannelCaps(admin, privText)).toMatchObject({
    canView: false,
    canSend: false,
    canEdit: false,
    canDelete: false,
    canManagePermissions: false,
    restrictedBadge: "private",
  });

  const pubRo = makeChan("ch-ro", "text", {
    textControlEnabled: true,
    textRoles: [100],
  });
  expect(oopzChannelCaps(admin, pubRo)).toMatchObject({
    canView: true,
    canSend: false,
    canEdit: true,
    canDelete: true,
    canManagePermissions: true,
    restrictedBadge: "readonly",
  });

  const voiceRo = makeChan("ch-v", "voice", {
    voiceControlEnabled: true,
    voiceRoles: [100],
  });
  expect(oopzChannelCaps(admin, voiceRo)).toMatchObject({
    canView: true,
    canConnectVoice: true,
    canSpeak: false,
    canEdit: true,
    restrictedBadge: "none",
  });

  const artRo = makeChan("ch-a", "unknown", {
    articleControlEnabled: true,
    articleRoles: [100],
  }, { article: true });
  expect(oopzChannelCaps(admin, artRo)).toMatchObject({
    canView: true,
    canPostArticle: false,
    canEdit: true,
    restrictedBadge: "readonly",
  });
});

test("OOPZ 域主绕过全部限制且可管理身份组定义", () => {
  const owner = makeAccess({ master: true, myRoles: [100, 102], privilegeKeys: [] });
  expect(hasOopzPrivilege(owner, OopzPrivilege.OPERATE_LOG_VIEW)).toBe(true);
  expect(oopzGuildCaps(owner)).toMatchObject({
    manageCategories: true,
    manageChannels: true,
    manageRoles: true,
    assignMemberRoles: true,
    voiceDeafen: false,
  });

  const locked = makeChan("ch-all", "unknown", {
    accessEnabled: true,
    textControlEnabled: true,
    voiceControlEnabled: true,
    articleControlEnabled: true,
  }, { article: true });
  expect(oopzChannelCaps(owner, locked)).toMatchObject({
    canView: true,
    canSend: true,
    canSpeak: true,
    canPostArticle: true,
    canEdit: true,
    canDelete: true,
    canManagePermissions: true,
    restrictedBadge: "private",
  });
});

test("OOPZ 语音密码绕过私密拦截，a7X 编辑门控跟随可见性，everyoneRoleId 与帖子角色生效", () => {
  const admin = makeAccess({
    privilegeKeys: [OopzPrivilege.MANAGE_CHANNEL, OopzPrivilege.MOVE_MEMBER],
    privateChannels: ["ch-granted"],
  });
  const pwVoice = makeChan("ch-pw-v", "voice", { accessEnabled: true }, { password: true });
  expect(oopzChannelCaps(admin, pwVoice)).toMatchObject({
    canView: true,
    canConnectVoice: true,
    canEdit: true,
    canDelete: true,
    canManagePermissions: true,
    canVoiceManage: true,
    restrictedBadge: "password",
  });

  const pwText = makeChan("ch-pw-t", "text", { accessEnabled: true }, { password: true });
  expect(oopzChannelCaps(admin, pwText)).toMatchObject({
    canView: false,
    canEdit: false,
    restrictedBadge: "private",
  });

  const granted = makeChan("ch-granted", "unknown", {
    accessEnabled: true,
    articleControlEnabled: true,
    articleRoles: [101],
  }, { article: true });
  expect(oopzChannelCaps(admin, granted)).toMatchObject({
    canView: true,
    canPostArticle: true,
    canEdit: true,
    canManagePermissions: true,
    restrictedBadge: "private",
  });

  const member = makeAccess({ myRoles: [], privilegeKeys: [], privateChannels: ["ch-granted"] });
  expect(oopzChannelCaps(member, granted)).toMatchObject({
    canView: true,
    canPostArticle: false,
    canEdit: false,
    canManagePermissions: false,
  });

  const everyoneAllowed = makeChan("ch-ev", "text", {
    textControlEnabled: true,
    textRoles: [102],
  });
  expect(oopzChannelCaps(member, everyoneAllowed).canSend).toBe(true);

  const legacySecret: ChannelPermNode = { id: "legacy", type: "text", secret: true };
  expect(oopzChannelCaps(member, legacySecret)).toMatchObject({
    canView: false,
    restrictedBadge: "private",
  });
});

test("OOPZ 分类权限仅看 MANAGE_GROUP 且无分类覆写，统一出口双平台分发一致", () => {
  const grpAdmin = makeAccess({ privilegeKeys: [OopzPrivilege.MANAGE_GROUP] });
  const chAdmin = makeAccess({ privilegeKeys: [OopzPrivilege.MANAGE_CHANNEL] });
  expect(oopzCategoryCaps(grpAdmin, { id: "g1" })).toMatchObject({
    canView: true,
    canEdit: true,
    canDelete: true,
    canSort: true,
    canManagePermissions: false,
  });
  expect(oopzCategoryCaps(chAdmin, { id: "g1" })).toMatchObject({
    canEdit: false,
    canDelete: false,
    canSort: false,
    canManagePermissions: false,
  });
  expect(oopzCategoryCaps(grpAdmin, { id: "_0", loose: true }).canEdit).toBe(false);

  expect(guildCaps("oopz", grpAdmin)).toEqual(oopzGuildCaps(grpAdmin));
  expect(channelCaps("oopz", chAdmin, "me", makeChan("c1", "text"))).toEqual(
    oopzChannelCaps(chAdmin, makeChan("c1", "text")),
  );
  expect(categoryCaps("oopz", grpAdmin, "me", { id: "g1" })).toEqual(oopzCategoryCaps(grpAdmin, { id: "g1" }));
});

test("OOPZ secret 无密码语音频道始终允许点连，且只读徽章按当前账号真实发言权判定", () => {
  const admin = makeAccess({
    myRoles: [101, 102],
    privilegeKeys: [OopzPrivilege.MANAGE_CHANNEL],
    privateChannels: [],
  });
  const secretNoPwVoice = makeChan(
    "ov-secret",
    "voice",
    { accessEnabled: true },
    { secret: true, password: false },
  );
  expect(oopzChannelCaps(admin, secretNoPwVoice)).toMatchObject({
    canView: false,
    canConnectVoice: true,
    canEdit: false,
    canDelete: false,
    restrictedBadge: "private",
  });

  const legacySecretVoice: ChannelPermNode = {
    id: "ov-legacy-secret",
    type: "voice",
    secret: true,
    password: false,
  };
  expect(oopzChannelCaps(admin, legacySecretVoice)).toMatchObject({
    canView: false,
    canConnectVoice: true,
    canEdit: false,
    restrictedBadge: "private",
  });

  const owner = makeAccess({ master: true, myRoles: [100, 102] });
  const textCtrl = makeChan("ot-ctrl", "text", { textControlEnabled: true, textRoles: [100, 101] });
  const artCtrl = makeChan(
    "oa-ctrl",
    "unknown",
    { articleControlEnabled: true, articleRoles: [100, 101] },
    { article: true },
  );
  expect(oopzChannelCaps(owner, textCtrl).restrictedBadge).toBe("none");
  expect(oopzChannelCaps(owner, artCtrl).restrictedBadge).toBe("none");
  expect(oopzChannelCaps(admin, textCtrl).restrictedBadge).toBe("none");
  expect(oopzChannelCaps(admin, artCtrl).restrictedBadge).toBe("none");

  const plainMember = makeAccess({ myRoles: [102] });
  expect(oopzChannelCaps(plainMember, textCtrl).restrictedBadge).toBe("readonly");
  expect(oopzChannelCaps(plainMember, artCtrl).restrictedBadge).toBe("readonly");
});
