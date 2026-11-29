import type { GuildAccess, Role } from "../../../lib/perms";

export const OOPZ_NAME_MAX = 20;
export const OOPZ_VOICE_LIMIT_MIN = 1;
export const OOPZ_VOICE_LIMIT_MAX = 100;
export const OOPZ_VOICE_LIMIT_DEFAULT = 50;
export const OOPZ_PASSWORD_MAX = 15;

export const OOPZ_GAP_OPTIONS: ReadonlyArray<{ value: number; label: string }> = [
  { value: 0, label: "关闭" },
  { value: 5, label: "5 秒" },
  { value: 10, label: "10 秒" },
  { value: 15, label: "15 秒" },
  { value: 30, label: "30 秒" },
  { value: 60, label: "1 分钟" },
  { value: 120, label: "2 分钟" },
  { value: 300, label: "5 分钟" },
  { value: 600, label: "10 分钟" },
  { value: 900, label: "15 分钟" },
  { value: 1800, label: "30 分钟" },
  { value: 3600, label: "1 小时" },
  { value: 7200, label: "2 小时" },
  { value: 21600, label: "6 小时" },
];

export const OOPZ_VOICE_QUALITY_OPTIONS: ReadonlyArray<{ value: string; label: string }> = [
  { value: "16k", label: "16k 流畅" },
  { value: "64k", label: "64k 高音质" },
  { value: "128k", label: "128k 极高音质" },
  { value: "192k", label: "192k 无损音质" },
];

export const OOPZ_VOICE_DELAY_OPTIONS: ReadonlyArray<{ value: string; label: string }> = [
  { value: "LOW", label: "低延迟" },
  { value: "STANDARD", label: "标准延迟" },
];

export function ownerRoleIdOf(access?: GuildAccess): number | null {
  if (!access) return null;
  if (access.ownerRoleId != null && access.ownerRoleId !== 0) return access.ownerRoleId;
  const hit = access.roles.find((r) => r.kind === "owner");
  return hit ? hit.id : null;
}

export function ensureOwnerRole(
  roleIds: readonly number[],
  ownerRoleId: number | null,
): number[] {
  const out: number[] = [];
  const seen = new Set<number>();
  if (ownerRoleId !== null) {
    out.push(ownerRoleId);
    seen.add(ownerRoleId);
  }
  for (const id of roleIds) {
    if (!seen.has(id)) {
      seen.add(id);
      out.push(id);
    }
  }
  return out;
}

export function toggleOopzRole(
  roleIds: readonly number[],
  roleId: number,
  ownerRoleId: number | null,
): number[] {
  if (ownerRoleId !== null && roleId === ownerRoleId) {
    return ensureOwnerRole(roleIds, ownerRoleId);
  }
  const hasRole = roleIds.includes(roleId);
  const next = hasRole ? roleIds.filter((id) => id !== roleId) : [...roleIds, roleId];
  return ensureOwnerRole(next, ownerRoleId);
}

export function toggleOopzAccessControl(
  nextEnabled: boolean,
  currentRoles: readonly number[],
  currentMembers: readonly string[],
  opts: { isMaster: boolean; selfUid: string; ownerRoleId: number | null },
): {
  accessControlEnabled: boolean;
  accessibleRoles: number[];
  accessibleMembers: string[];
  addedSelf: boolean;
} {
  if (!nextEnabled) {
    return {
      accessControlEnabled: false,
      accessibleRoles: [...currentRoles],
      accessibleMembers: [...currentMembers],
      addedSelf: false,
    };
  }
  const roles = ensureOwnerRole(currentRoles, opts.ownerRoleId);
  const members = [...currentMembers];
  let addedSelf = false;
  if (!opts.isMaster && opts.selfUid && !members.includes(opts.selfUid)) {
    members.push(opts.selfUid);
    addedSelf = true;
  }
  return {
    accessControlEnabled: true,
    accessibleRoles: roles,
    accessibleMembers: members,
    addedSelf,
  };
}

export function wouldOopzSelfLock(
  access: GuildAccess | undefined,
  meId: string,
  nextAccessEnabled: boolean,
  nextRoles: readonly number[],
  nextMemberUids: readonly string[],
): boolean {
  if (!access || access.master || !nextAccessEnabled) return false;
  if (meId && nextMemberUids.includes(meId)) return false;
  if (access.myRoles.some((r) => nextRoles.includes(r))) return false;
  const everyone = access.everyoneRoleId ?? 0;
  if (everyone !== 0 && nextRoles.includes(everyone)) return false;
  return true;
}

export function validateOopzPassword(hasPassword: boolean, password: string): string | null {
  if (!hasPassword) return null;
  if (!/^\d{1,15}$/.test(password)) return "密码须为 1 至 15 位数字";
  return null;
}

export function oopzSortedRoles(
  roles: readonly Role[],
  includeEveryone: boolean,
  selectedIds: readonly number[] = [],
): Role[] {
  const rankOf = (r: Role) => {
    if (r.kind === "owner") return 3;
    if (r.kind === "everyone") return 1;
    return 2;
  };
  return roles
    .filter((r) => includeEveryone || r.kind !== "everyone" || selectedIds.includes(r.id))
    .slice()
    .sort((a, b) => {
      const kDiff = rankOf(b) - rankOf(a);
      if (kDiff !== 0) return kDiff;
      const posA = a.rank ?? a.position;
      const posB = b.rank ?? b.position;
      return posB - posA || a.id - b.id;
    });
}
