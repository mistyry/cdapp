import { kookCategoryCaps, kookChannelCaps, kookGuildCaps } from "./perms/kook";
import { oopzCategoryCaps, oopzChannelCaps, oopzGuildCaps } from "./perms/oopz";
import type {
  CategoryPermNode,
  ChannelCaps,
  ChannelPermNode,
  GuildAccess,
  GuildCaps,
  PermsPlatform,
} from "./perms/types";

export * from "./perms/types";
export {
  ALL,
  KOOK_CHANNEL_PERM_GROUPS,
  PERM_NAMES,
  Perm,
  andNot,
  basePerms,
  bitOf,
  channelPerms,
  checkKookSelfLock,
  checkPerms,
  has,
  isKookChannelRestricted,
  kookCategoryCaps,
  kookChannelCaps,
  kookChannelPermGroupsFor,
  kookGuildCaps,
  or,
  type KookChannelPermGroup,
  type KookChannelPermItem,
  type KookChannelPermKind,
  type KookPermGroupKey,
  type KookPermTarget,
  type PermCheck,
  type PermStep,
} from "./perms/kook";
export {
  ALL_OOPZ_PRIVILEGE_KEYS,
  OopzPrivilege,
  hasOopzPrivilege,
  isOopzAccessEnabled,
  oopzCategoryCaps,
  oopzChannelCaps,
  oopzGuildCaps,
  type OopzPrivilegeKey,
} from "./perms/oopz";

export function guildCaps(platform: PermsPlatform, access: GuildAccess): GuildCaps {
  return platform === "oopz" ? oopzGuildCaps(access) : kookGuildCaps(access);
}

export function channelCaps(
  platform: PermsPlatform,
  access: GuildAccess,
  meId: string,
  node: ChannelPermNode,
): ChannelCaps {
  return platform === "oopz" ? oopzChannelCaps(access, node) : kookChannelCaps(access, meId, node);
}

export function categoryCaps(
  platform: PermsPlatform,
  access: GuildAccess,
  meId: string,
  grp: CategoryPermNode,
): ChannelCaps {
  return platform === "oopz" ? oopzCategoryCaps(access, grp) : kookCategoryCaps(access, meId, grp);
}
