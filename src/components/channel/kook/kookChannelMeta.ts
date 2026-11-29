import {
  ALL,
  Perm,
  andNot,
  basePerms,
  bitOf,
  channelPerms,
  checkKookSelfLock,
  has,
  or,
  type GuildAccess,
  type KookChannelPermItem,
  type KookPermTarget,
  type Overwrite,
  type UserOverwrite,
} from "../../../lib/perms";

export const KOOK_NAME_MAX = 100;
export const KOOK_TOPIC_MAX = 500;
export const KOOK_VOICE_LIMIT_MAX = 99;
export const KOOK_PASSWORD_MAX = 12;

export const KOOK_SLOW_MODE_OPTIONS: ReadonlyArray<{ value: number; label: string }> = [
  { value: 0, label: "关闭" },
  { value: 5_000, label: "5 秒" },
  { value: 10_000, label: "10 秒" },
  { value: 15_000, label: "15 秒" },
  { value: 30_000, label: "30 秒" },
  { value: 60_000, label: "1 分钟" },
  { value: 120_000, label: "2 分钟" },
  { value: 300_000, label: "5 分钟" },
  { value: 600_000, label: "10 分钟" },
  { value: 900_000, label: "15 分钟" },
  { value: 1_800_000, label: "30 分钟" },
  { value: 3_600_000, label: "1 小时" },
  { value: 7_200_000, label: "2 小时" },
  { value: 21_600_000, label: "6 小时" },
];

export const KOOK_VOICE_QUALITY_OPTIONS: ReadonlyArray<{ value: string; label: string }> = [
  { value: "1", label: "流畅" },
  { value: "2", label: "正常" },
  { value: "3", label: "高质量" },
];

export const KOOK_POST_LAYOUT_OPTIONS: ReadonlyArray<{ value: number; label: string }> = [
  { value: 1, label: "列表" },
  { value: 2, label: "图集" },
];

export const KOOK_POST_SORT_OPTIONS: ReadonlyArray<{ value: number; label: string }> = [
  { value: 1, label: "最新回复" },
  { value: 2, label: "最新发布" },
];

export type PermTriState = "deny" | "inherit" | "allow";

export function kookTargetKey(target: KookPermTarget): string {
  return "roleId" in target ? `r:${target.roleId}` : `u:${target.userId}`;
}

export function getPermTriState(allow: number, deny: number, bit: number): PermTriState {
  const mask = bitOf(bit);
  if (has(deny, mask)) return "deny";
  if (has(allow, mask)) return "allow";
  return "inherit";
}

export function setPermTriState(
  allow: number,
  deny: number,
  bit: number,
  next: PermTriState,
): { allow: number; deny: number } {
  const mask = bitOf(bit);
  if (next === "allow") {
    return { allow: or(allow, mask), deny: andNot(deny, mask) };
  }
  if (next === "deny") {
    return { allow: andNot(allow, mask), deny: or(deny, mask) };
  }
  return { allow: andNot(allow, mask), deny: andNot(deny, mask) };
}

export function isKookPermItemDisabled(
  item: KookChannelPermItem,
  allow: number,
  deny: number,
  callerPerms: number,
): boolean {
  if (callerPerms !== ALL && !has(callerPerms, item.mask)) return true;
  if (item.disabledWhenAllow?.some((b) => getPermTriState(allow, deny, b) === "allow")) {
    return true;
  }
  return false;
}

export function validateKookPermChange(
  access: GuildAccess | undefined,
  meId: string,
  overwrites: Overwrite[],
  userOverwrites: UserOverwrite[],
  target: KookPermTarget,
  nextAllow: number,
  nextDeny: number,
): string | null {
  if (!access || !meId) return null;
  if (
    checkKookSelfLock(
      access,
      meId,
      overwrites,
      userOverwrites,
      target,
      nextAllow,
      nextDeny,
    )
  ) {
    return "不可移除自身权限管理";
  }
  return null;
}

function applyKookDraft(
  overwrites: readonly Overwrite[],
  userOverwrites: readonly UserOverwrite[],
  target: KookPermTarget,
  allow: number,
  deny: number,
): { ow: Overwrite[]; uow: UserOverwrite[] } {
  const cleanAllow = andNot(allow, deny);
  if ("roleId" in target) {
    let found = false;
    const ow = overwrites.map((o) => {
      if (o.roleId !== target.roleId) return o;
      found = true;
      return { roleId: target.roleId, allow: cleanAllow, deny };
    });
    if (!found) ow.push({ roleId: target.roleId, allow: cleanAllow, deny });
    return { ow, uow: [...userOverwrites] };
  }
  let found = false;
  const uow = userOverwrites.map((u) => {
    if (u.userId !== target.userId) return u;
    found = true;
    return { userId: target.userId, allow: cleanAllow, deny };
  });
  if (!found) uow.push({ userId: target.userId, allow: cleanAllow, deny });
  return { ow: [...overwrites], uow };
}

export function checkKookRemoveSelfLock(
  access: GuildAccess | undefined,
  meId: string,
  overwrites: readonly Overwrite[],
  userOverwrites: readonly UserOverwrite[],
  target: KookPermTarget,
): boolean {
  if (!access || !meId || basePerms(access) === ALL) return false;
  const before = channelPerms(access, meId, [...overwrites], [...userOverwrites]);
  const needManage = has(before, Perm.MANAGE_ROLES);
  const needView = has(before, Perm.VIEW);
  if (!needManage && !needView) return false;
  const nextOw =
    "roleId" in target
      ? overwrites.filter((o) => o.roleId !== target.roleId)
      : [...overwrites];
  const nextUow =
    "userId" in target
      ? userOverwrites.filter((u) => u.userId !== target.userId)
      : [...userOverwrites];
  const after = channelPerms(access, meId, nextOw, nextUow);
  return (needManage && !has(after, Perm.MANAGE_ROLES)) || (needView && !has(after, Perm.VIEW));
}

export function checkKookSyncSelfLock(
  access: GuildAccess | undefined,
  meId: string,
  parentOverwrites: readonly Overwrite[],
  parentUserOverwrites: readonly UserOverwrite[],
): boolean {
  if (!access || !meId || basePerms(access) === ALL) return false;
  const after = channelPerms(access, meId, [...parentOverwrites], [...parentUserOverwrites]);
  return !has(after, Perm.MANAGE_ROLES);
}

export type KookPermDraftItem = {
  target: KookPermTarget;
  allow: number;
  deny: number;
};

function draftPriority(
  draft: KookPermDraftItem,
  curOw: readonly Overwrite[],
  curUow: readonly UserOverwrite[],
): number {
  const cleanAllow = andNot(draft.allow, draft.deny);
  const t = draft.target;
  const prev =
    "roleId" in t
      ? curOw.find((o) => o.roleId === t.roleId)
      : curUow.find((u) => u.userId === t.userId);
  const prevAllow = prev?.allow ?? 0;
  const prevDeny = prev?.deny ?? 0;
  let score = 0;
  if (has(cleanAllow, Perm.MANAGE_ROLES) && !has(prevAllow, Perm.MANAGE_ROLES)) score += 8;
  if (has(cleanAllow, Perm.VIEW) && !has(prevAllow, Perm.VIEW)) score += 4;
  if (
    (has(prevDeny, Perm.MANAGE_ROLES) && !has(draft.deny, Perm.MANAGE_ROLES)) ||
    (has(prevDeny, Perm.VIEW) && !has(draft.deny, Perm.VIEW))
  ) {
    score += 2;
  }
  if (has(draft.deny, Perm.MANAGE_ROLES) || has(draft.deny, Perm.VIEW)) score -= 4;
  if (
    (has(prevAllow, Perm.MANAGE_ROLES) && !has(cleanAllow, Perm.MANAGE_ROLES)) ||
    (has(prevAllow, Perm.VIEW) && !has(cleanAllow, Perm.VIEW))
  ) {
    score -= 2;
  }
  return score;
}

export function orderKookPermDrafts<T extends KookPermDraftItem>(
  access: GuildAccess | undefined,
  meId: string,
  currentOverwrites: readonly Overwrite[],
  currentUserOverwrites: readonly UserOverwrite[],
  drafts: readonly T[],
): T[] | null {
  if (!drafts.length || !access || !meId || basePerms(access) === ALL) return [...drafts];
  const initial = channelPerms(access, meId, [...currentOverwrites], [...currentUserOverwrites]);
  const needManage = has(initial, Perm.MANAGE_ROLES);
  const needView = has(initial, Perm.VIEW);
  if (!needManage && !needView) return [...drafts];
  const isSafe = (ow: Overwrite[], uow: UserOverwrite[]) => {
    const p = channelPerms(access, meId, ow, uow);
    return (!needManage || has(p, Perm.MANAGE_ROLES)) && (!needView || has(p, Perm.VIEW));
  };
  let finalOw = [...currentOverwrites];
  let finalUow = [...currentUserOverwrites];
  for (const d of drafts) {
    const next = applyKookDraft(finalOw, finalUow, d.target, d.allow, d.deny);
    finalOw = next.ow;
    finalUow = next.uow;
  }
  if (!isSafe(finalOw, finalUow)) return null;

  let curOw = [...currentOverwrites];
  let curUow = [...currentUserOverwrites];
  const remaining = [...drafts];
  const ordered: T[] = [];
  while (remaining.length) {
    let bestIdx = -1;
    let bestScore = Number.NEGATIVE_INFINITY;
    let bestNext: { ow: Overwrite[]; uow: UserOverwrite[] } | null = null;
    for (let i = 0; i < remaining.length; i++) {
      const cand = remaining[i];
      const next = applyKookDraft(curOw, curUow, cand.target, cand.allow, cand.deny);
      if (!isSafe(next.ow, next.uow)) continue;
      const score = draftPriority(cand, curOw, curUow);
      if (score > bestScore) {
        bestScore = score;
        bestIdx = i;
        bestNext = next;
      }
    }
    if (bestIdx < 0 || !bestNext) return null;
    ordered.push(remaining.splice(bestIdx, 1)[0]);
    curOw = bestNext.ow;
    curUow = bestNext.uow;
  }
  return ordered;
}

export function kookRoleColorHex(color: number): string | undefined {
  if (!Number.isFinite(color) || color <= 0 || color > 0xffffff) return undefined;
  return `#${Math.trunc(color).toString(16).padStart(6, "0")}`;
}
