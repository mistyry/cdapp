import type { Overwrite, UserOverwrite } from "../perms";
import { invoke, withOptional } from "./invoke";

export type ChannelKind = "category" | "text" | "voice" | "article" | "radio" | "unknown";

export type KookChannelCreateReq = {
  guildId: string;
  name: string;
  isCategory?: boolean;
  type?: number;
  parentId?: string;
  topic?: string;
  slowMode?: number;
  slowModeReply?: number;
  defaultLayout?: number;
  sortOrder?: number;
  limitAmount?: number;
  voiceQuality?: string;
  password?: string;
  private?: boolean;
  privateRoleIds?: number[];
  privateUserIds?: string[];
};

export type KookChannelUpdateReq = {
  channelId: string;
  guildId?: string;
  isCategory?: boolean;
  name?: string;
  topic?: string;
  slowMode?: number;
  slowModeReply?: number;
  defaultLayout?: number;
  sortOrder?: number;
  limitAmount?: number;
  voiceQuality?: string;
  password?: string;
  defaultDisplay?: number;
  parentId?: string;
};

export type KookChannelDetail = {
  id: string;
  guildId: string;
  name: string;
  kind: ChannelKind;
  rawType: number;
  isCategory: boolean;
  parentId: string | null;
  level: number;
  topic: string;
  slowMode: number;
  slowModeReply: number;
  defaultLayout: number;
  sortOrder: number;
  limitAmount: number;
  voiceQuality: string;
  hasPassword: boolean;
  isPrivate: boolean;
  defaultDisplay: number;
  permissionSync: boolean;
  overwrites: Overwrite[];
  userOverwrites: UserOverwrite[];
};

export type KookUserOverwriteItem = {
  userId: string;
  username: string;
  nickname: string;
  identifyNum: string;
  avatar: string;
  allow: number;
  deny: number;
};

export type KookChannelPerms = {
  permissionSync: boolean;
  overwrites: Overwrite[];
  userOverwrites: KookUserOverwriteItem[];
};

export type KookOverwriteUpdated = {
  roleId?: number;
  userId?: string;
  allow: number;
  deny: number;
};

export type KookMemberCandidate = {
  id: string;
  username: string;
  nickname: string;
  identifyNum: string;
  avatar: string;
  bot: boolean;
};

export type KookRoleTarget = { roleId: number } | { userId: string };

function targetFields(target: KookRoleTarget): Record<string, unknown> {
  return "roleId" in target ? { roleId: target.roleId } : { userId: target.userId };
}

export const kookChannelCreate = (req: KookChannelCreateReq) =>
  invoke<KookChannelDetail>("kook_channel_create", { req });

export const kookChannelDetail = (channelId: string) =>
  invoke<KookChannelDetail>("kook_channel_detail", { channelId });

export const kookChannelUpdate = (req: KookChannelUpdateReq) =>
  invoke<KookChannelDetail>("kook_channel_update", { req });

export const kookChannelSort = (
  channelId: string,
  level: number,
  parentId?: string | null,
  guildId?: string,
) =>
  invoke<KookChannelDetail>(
    "kook_channel_sort",
    withOptional({ channelId, level }, { parentId: parentId ?? undefined, guildId }),
  );

export const kookChannelDelete = (channelId: string, guildId?: string) =>
  invoke<void>("kook_channel_delete", withOptional({ channelId }, { guildId }));

export const kookChannelPermsGet = (channelId: string) =>
  invoke<KookChannelPerms>("kook_channel_perms_get", { channelId });

export const kookChannelRoleCreate = (
  channelId: string,
  target: KookRoleTarget,
  guildId?: string,
) =>
  invoke<void>(
    "kook_channel_role_create",
    withOptional({ channelId }, { ...targetFields(target), guildId }),
  );

export const kookChannelRoleUpdate = (
  channelId: string,
  target: KookRoleTarget,
  allow: number,
  deny: number,
  guildId?: string,
) =>
  invoke<KookOverwriteUpdated>(
    "kook_channel_role_update",
    withOptional({ channelId, allow, deny }, { ...targetFields(target), guildId }),
  );

export const kookChannelRoleDelete = (
  channelId: string,
  target: KookRoleTarget,
  guildId?: string,
) =>
  invoke<void>(
    "kook_channel_role_delete",
    withOptional({ channelId }, { ...targetFields(target), guildId }),
  );

export const kookChannelRoleSync = (channelId: string, guildId?: string) =>
  invoke<KookChannelPerms>("kook_channel_role_sync", withOptional({ channelId }, { guildId }));

export const kookMemberSearch = (guildId: string, search: string, page?: number) =>
  invoke<KookMemberCandidate[]>(
    "kook_member_search",
    withOptional({ guildId, search }, { page }),
  );

export const kookChannelApi = {
  kookChannelCreate,
  kookChannelDetail,
  kookChannelUpdate,
  kookChannelSort,
  kookChannelDelete,
  kookChannelPermsGet,
  kookChannelRoleCreate,
  kookChannelRoleUpdate,
  kookChannelRoleDelete,
  kookChannelRoleSync,
  kookMemberSearch,
};
