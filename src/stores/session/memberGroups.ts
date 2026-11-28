import type { MemberDto } from "../../lib/api";
import type { Role } from "../../lib/perms";
import type { MemberList } from "../types";

const MOBILE_OS = new Set(["ios", "android", "mobile", "iphone", "ipad"]);

export type MemberGroup = {
  key: string;
  kind: "hoist" | "online" | "offline";
  roleId?: number;
  title: string;
  count: number;
  items: MemberDto[];
};

export function isMobileOs(os?: string): boolean {
  return typeof os === "string" && MOBILE_OS.has(os.trim().toLowerCase());
}

export function resolveHoistRole(
  roleIds: number[],
  accessRoles?: Role[],
): { hoistRoleId?: number; hoistRoleName?: string } {
  if (!roleIds.length || !accessRoles?.length) {
    return { hoistRoleId: undefined, hoistRoleName: undefined };
  }
  const owned = new Set(roleIds);
  let best: Role | undefined;
  for (const r of accessRoles) {
    if (!r.hoist || r.id === 0 || !owned.has(r.id)) continue;
    if (!best || r.position < best.position || (r.position === best.position && r.id < best.id)) {
      best = r;
    }
  }
  return best
    ? { hoistRoleId: best.id, hoistRoleName: best.name || undefined }
    : { hoistRoleId: undefined, hoistRoleName: undefined };
}

export function groupMembers(
  list: MemberList,
  accessRoles?: Role[],
): MemberGroup[] {
  const roleMap = new Map<number, Role>();
  if (accessRoles) {
    for (const r of accessRoles) {
      if (r.id !== 0) roleMap.set(r.id, r);
    }
  }
  const hoistBuckets = new Map<number, { roleId: number; title: string; items: MemberDto[] }>();
  const onlineItems: MemberDto[] = [];
  const offlineItems: MemberDto[] = [];

  for (const m of list.items) {
    if (!m.online) {
      offlineItems.push(m);
      continue;
    }
    const hid = m.hoistRoleId;
    if (hid) {
      let bucket = hoistBuckets.get(hid);
      if (!bucket) {
        bucket = { roleId: hid, title: "", items: [] };
        hoistBuckets.set(hid, bucket);
      }
      if (!bucket.title) {
        const rawName = roleMap.get(hid)?.name?.trim() || m.hoistRoleName?.trim() || "";
        if (rawName) bucket.title = rawName;
      }
      bucket.items.push(m);
    } else {
      onlineItems.push(m);
    }
  }

  const groups: MemberGroup[] = [];
  let loadedHoistCount = 0;
  for (const bucket of hoistBuckets.values()) {
    loadedHoistCount += bucket.items.length;
    const title = roleMap.get(bucket.roleId)?.name?.trim() || bucket.title || "";
    const gc = list.groupCounts?.[String(bucket.roleId)];
    const count = gc !== undefined ? Math.max(bucket.items.length, gc) : bucket.items.length;
    groups.push({
      key: `hoist:${bucket.roleId}`,
      kind: "hoist",
      roleId: bucket.roleId,
      title,
      count,
      items: bucket.items,
    });
  }

  if (onlineItems.length) {
    const gc = list.groupCounts?.online;
    const count =
      gc !== undefined
        ? Math.max(onlineItems.length, gc)
        : Math.max(onlineItems.length, list.online - loadedHoistCount);
    groups.push({
      key: "online",
      kind: "online",
      title: "在线",
      count,
      items: onlineItems,
    });
  }

  if (offlineItems.length) {
    const gc = list.groupCounts?.offline;
    const count =
      gc !== undefined
        ? Math.max(offlineItems.length, gc)
        : Math.max(offlineItems.length, list.offline);
    groups.push({
      key: "offline",
      kind: "offline",
      title: "离线",
      count,
      items: offlineItems,
    });
  }

  return groups;
}

export function sortKookMembers(items: MemberDto[], accessRoles?: Role[]): MemberDto[] {
  const posMap = new Map<number, number>();
  if (accessRoles) {
    for (const r of accessRoles) posMap.set(r.id, r.position);
  }
  const firstOrder = new Map<number, number>();
  items.forEach((m, idx) => {
    if (m.online && m.hoistRoleId && !firstOrder.has(m.hoistRoleId)) {
      firstOrder.set(m.hoistRoleId, idx);
    }
  });
  const bucket = (m: MemberDto) => (!m.online ? 2 : m.hoistRoleId ? 0 : 1);
  return [...items].sort((a, b) => {
    const ba = bucket(a);
    const bb = bucket(b);
    if (ba !== bb) return ba - bb;
    if (ba === 0) {
      const ra = a.hoistRoleId!;
      const rb = b.hoistRoleId!;
      if (ra !== rb) {
        const pa = posMap.get(ra) ?? Number.MAX_SAFE_INTEGER;
        const pb = posMap.get(rb) ?? Number.MAX_SAFE_INTEGER;
        if (pa !== pb) return pa - pb;
        return (firstOrder.get(ra) ?? 0) - (firstOrder.get(rb) ?? 0) || ra - rb;
      }
    }
    return 0;
  });
}
