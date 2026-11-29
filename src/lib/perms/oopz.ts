import type {
  CategoryPermNode,
  ChannelCaps,
  ChannelPermNode,
  GuildAccess,
  GuildCaps,
  RestrictedBadge,
} from "./types";

export const OopzPrivilege = {
  MANAGE_GROUP: "MANAGE_GROUP",
  MANAGE_CHANNEL: "MANAGE_CHANNEL",
  MANAGE_ROLE_MEMBER: "MANAGE_ROLE_MEMBER",
  MOVE_VOICE: "MOVE_VOICE",
  BLOCK_MEMBER: "BLOCK_MEMBER",
  DISABLE_TEXT: "DISABLE_TEXT",
  DISABLE_VOICE: "DISABLE_VOICE",
  MOVE_MEMBER: "MOVE_MEMBER",
  MENTION_ALL: "MENTION_ALL",
  TOP_MESSAGE: "TOP_MESSAGE",
  RECALL_MESSAGE: "RECALL_MESSAGE",
  IMPORTANT_MESSAGE: "IMPORTANT_MESSAGE",
  ORGANIZE_LOTTERY: "ORGANIZE_LOTTERY",
  UNLIMITED_CHAT: "UNLIMITED_CHAT",
  REMOVE_MEMBER: "REMOVE_MEMBER",
  OPERATE_LOG_VIEW: "OPERATE_LOG_VIEW",
} as const;

export type OopzPrivilegeKey = (typeof OopzPrivilege)[keyof typeof OopzPrivilege];

export const ALL_OOPZ_PRIVILEGE_KEYS: readonly OopzPrivilegeKey[] = [
  OopzPrivilege.MANAGE_GROUP,
  OopzPrivilege.MANAGE_CHANNEL,
  OopzPrivilege.MANAGE_ROLE_MEMBER,
  OopzPrivilege.MOVE_VOICE,
  OopzPrivilege.BLOCK_MEMBER,
  OopzPrivilege.DISABLE_TEXT,
  OopzPrivilege.DISABLE_VOICE,
  OopzPrivilege.MOVE_MEMBER,
  OopzPrivilege.MENTION_ALL,
  OopzPrivilege.TOP_MESSAGE,
  OopzPrivilege.RECALL_MESSAGE,
  OopzPrivilege.IMPORTANT_MESSAGE,
  OopzPrivilege.ORGANIZE_LOTTERY,
  OopzPrivilege.UNLIMITED_CHAT,
  OopzPrivilege.REMOVE_MEMBER,
  OopzPrivilege.OPERATE_LOG_VIEW,
];

export function hasOopzPrivilege(a: GuildAccess, key: string): boolean {
  return a.master || (a.privilegeKeys ?? []).includes(key);
}

export function isOopzAccessEnabled(ch: ChannelPermNode): boolean {
  return ch.oopzAccess ? ch.oopzAccess.accessEnabled : Boolean(ch.secret && !ch.password);
}

function hasAnyRole(a: GuildAccess, allowed: readonly number[]): boolean {
  if (a.myRoles.some((r) => allowed.includes(r))) return true;
  const everyone = a.everyoneRoleId ?? 0;
  return everyone !== 0 && allowed.includes(everyone);
}

export function oopzGuildCaps(a: GuildAccess): GuildCaps {
  return {
    manageCategories: hasOopzPrivilege(a, OopzPrivilege.MANAGE_GROUP),
    manageChannels: hasOopzPrivilege(a, OopzPrivilege.MANAGE_CHANNEL),
    manageRoles: a.master,
    assignMemberRoles: hasOopzPrivilege(a, OopzPrivilege.MANAGE_ROLE_MEMBER),
    kickMembers: hasOopzPrivilege(a, OopzPrivilege.REMOVE_MEMBER),
    banMembers: hasOopzPrivilege(a, OopzPrivilege.BLOCK_MEMBER),
    moveVoice:
      hasOopzPrivilege(a, OopzPrivilege.MOVE_MEMBER) ||
      hasOopzPrivilege(a, OopzPrivilege.MOVE_VOICE),
    voiceMute: hasOopzPrivilege(a, OopzPrivilege.DISABLE_VOICE),
    voiceDeafen: false,
  };
}

export function oopzChannelCaps(a: GuildAccess, ch: ChannelPermNode): ChannelCaps {
  const oa = ch.oopzAccess;
  const accessEnabled = isOopzAccessEnabled(ch);
  const isVoice = ch.type === "voice";
  const isArticle = Boolean(ch.article);
  const canView =
    a.master ||
    !accessEnabled ||
    (isVoice && Boolean(ch.password)) ||
    (a.privateChannels ?? []).includes(ch.id);
  const canSend =
    canView &&
    (a.master || !oa?.textControlEnabled || hasAnyRole(a, oa.textRoles));
  const canSpeak =
    canView &&
    (a.master || !oa?.voiceControlEnabled || hasAnyRole(a, oa.voiceRoles));
  const canPostArticle =
    canView &&
    (a.master || !oa?.articleControlEnabled || hasAnyRole(a, oa.articleRoles));
  const manageChannels = hasOopzPrivilege(a, OopzPrivilege.MANAGE_CHANNEL);
  const canEdit = manageChannels && (!accessEnabled || canView);
  const canVoiceManage =
    hasOopzPrivilege(a, OopzPrivilege.MOVE_MEMBER) ||
    hasOopzPrivilege(a, OopzPrivilege.MOVE_VOICE);
  const isReadonly =
    !isVoice &&
    canView &&
    (isArticle ? !canPostArticle : ch.type === "text" && !canSend);
  const restrictedBadge: RestrictedBadge =
    isVoice && ch.password ? "password"
    : accessEnabled || Boolean(ch.secret) ? "private"
    : isReadonly ? "readonly"
    : "none";
  return {
    canView,
    canSend,
    canUpload: canSend,
    canReact: canView,
    canManageMessages: hasOopzPrivilege(a, OopzPrivilege.RECALL_MESSAGE),
    canConnectVoice: isVoice || canView,
    canSpeak,
    canVoiceManage,
    canServerMute: hasOopzPrivilege(a, OopzPrivilege.DISABLE_VOICE),
    canServerDeafen: false,
    canPostArticle,
    canReplyArticle: canSend,
    canEdit,
    canDelete: canEdit,
    canManagePermissions: canEdit,
    canSort: manageChannels,
    restrictedBadge,
  };
}

export function oopzCategoryCaps(a: GuildAccess, grp: CategoryPermNode): ChannelCaps {
  const manage = !grp.loose && hasOopzPrivilege(a, OopzPrivilege.MANAGE_GROUP);
  return {
    canView: true,
    canSend: false,
    canUpload: false,
    canReact: false,
    canManageMessages: false,
    canConnectVoice: false,
    canSpeak: false,
    canVoiceManage: false,
    canServerMute: false,
    canServerDeafen: false,
    canPostArticle: false,
    canReplyArticle: false,
    canEdit: manage,
    canDelete: manage,
    canManagePermissions: false,
    canSort: manage,
    restrictedBadge: "none",
  };
}
