import { api, type MemberActivity, type MemberDto, type Raw } from "../../lib/api";
import type { Role } from "../../lib/perms";
import { ui } from "../ui";
import { isMobileOs, resolveHoistRole, sortKookMembers } from "./memberGroups";
import { guildPlatform, platformGen, scopedPlatform, session, sessionUp, setSession, st } from "./state";

export const MEMBER_REFRESH_PAGES = 4;
export const memberKey = (guildId: string, channelId: string) => `${guildId}/${channelId}`;

let subscribed: string | null = null;
let pageOffsets: number[] = [];

export function subscribeMembers() {
  const m = session.members;
  const want = m && guildPlatform(m.guildId) === "kook" && sessionUp("kook") && m.items.length ? m.channelId : null;
  const gen = st.account;
  if (subscribed && subscribed !== want) {
    const old = subscribed;
    subscribed = null;
    api.subscribeMembers(old, -1, -1).catch(() => {});
  }
  if (!m || !want) return;
  subscribed = want;
  api.subscribeMembers(want, 0, m.items.length - 1).catch(() => {
    if (gen === st.account && subscribed === want) subscribed = null;
  });
}

export function closeMembers() {
  memberSeq++;
  pageOffsets = [];
  setSession("members", null);
  subscribeMembers();
}

function parseKookGame(g: unknown): MemberActivity | undefined {
  if (!g || typeof g !== "object") return undefined;
  const obj = g as Raw;
  if (obj.hidden === true) return undefined;
  const name = typeof obj.name === "string" ? obj.name.trim() : "";
  if (!name) return undefined;
  return {
    kind: Number(obj.game_type) === 6 ? "application" : "game",
    name,
  };
}

function parseKookMusic(m: unknown): MemberActivity | undefined {
  if (!m || typeof m !== "object") return undefined;
  const obj = m as Raw;
  const name = typeof obj.music_name === "string" ? obj.music_name.trim() : "";
  if (!name) return undefined;
  const detail = typeof obj.singer === "string" ? obj.singer.trim() : "";
  return detail ? { kind: "music", name, detail } : { kind: "music", name };
}

export function parseKookActivity(r: Raw): MemberActivity | undefined {
  return parseKookGame(r.game) ?? parseKookMusic(r.music);
}

function parseHoistInfo(raw: unknown): { hoistRoleId?: number; hoistRoleName?: string } {
  if (!raw || typeof raw !== "object") return { hoistRoleId: undefined, hoistRoleName: undefined };
  const obj = raw as Raw;
  const id = Number(obj.role_id);
  if (!Number.isFinite(id) || id === 0) return { hoistRoleId: undefined, hoistRoleName: undefined };
  const name = typeof obj.name === "string" ? obj.name.trim() : "";
  return { hoistRoleId: id, hoistRoleName: name || undefined };
}

function applyPresenceFields(
  r: Raw,
  cur: MemberDto | undefined,
  nextOnline: boolean,
  accessRoles?: Role[],
): Partial<MemberDto> {
  const p: Partial<MemberDto> = {};
  if (!nextOnline) {
    p.mobileOnline = false;
    p.hoistRoleId = undefined;
    p.hoistRoleName = undefined;
    return p;
  }
  if (typeof r.os === "string") p.mobileOnline = isMobileOs(r.os);
  if ("hoist_info" in r) {
    Object.assign(p, parseHoistInfo(r.hoist_info));
  } else if (Array.isArray(r.roles)) {
    const roles = r.roles.map(Number);
    if (accessRoles?.length) {
      Object.assign(p, resolveHoistRole(roles, accessRoles));
    } else if (cur?.hoistRoleId != null && roles.includes(cur.hoistRoleId)) {
      p.hoistRoleId = cur.hoistRoleId;
      p.hoistRoleName = cur.hoistRoleName;
    } else {
      p.hoistRoleId = undefined;
      p.hoistRoleName = undefined;
    }
  } else if (cur && !cur.online && cur.roles.length) {
    Object.assign(p, resolveHoistRole(cur.roles, accessRoles));
  }
  return p;
}

function mergeGroupCounts(
  prev?: Record<string, number>,
  next?: Record<string, number>,
): Record<string, number> | undefined {
  if (!prev && !next) return undefined;
  const out = { ...prev, ...next };
  return Object.keys(out).length ? out : undefined;
}

function memberGroupKey(m: MemberDto): string {
  if (!m.online) return "offline";
  return m.hoistRoleId ? String(m.hoistRoleId) : "online";
}

function pickGroupCounts(
  counts: Record<string, number> | undefined,
  items: MemberDto[],
): Record<string, number> | undefined {
  if (!counts || !items.length) return undefined;
  const keys = new Set(items.map(memberGroupKey));
  const out: Record<string, number> = {};
  for (const k of keys) {
    if (k in counts) out[k] = counts[k];
  }
  return Object.keys(out).length ? out : undefined;
}

function deriveCounts(
  total: number,
  fallbackOnline: number,
  fallbackOffline: number,
  groupCounts?: Record<string, number>,
): { online: number; offline: number } {
  if (!groupCounts) return { online: fallbackOnline, offline: fallbackOffline };
  if ("offline" in groupCounts) {
    const offline = Math.max(0, groupCounts.offline);
    return { online: Math.max(0, total - offline), offline };
  }
  let onlineSum = 0;
  let hasOnline = false;
  for (const [k, v] of Object.entries(groupCounts)) {
    if (k === "offline") continue;
    onlineSum += Math.max(0, v);
    hasOnline = true;
  }
  if (hasOnline) {
    const online = Math.min(total, onlineSum);
    return { online, offline: Math.max(0, total - online) };
  }
  return { online: fallbackOnline, offline: fallbackOffline };
}

export function memberPatch(r: Raw, cur?: MemberDto, accessRoles?: Role[]): Partial<MemberDto> {
  const p: Partial<MemberDto> = {};
  if (typeof r.online === "boolean") p.online = r.online;
  if (typeof r.nickname === "string") p.nickname = r.nickname;
  if (typeof r.username === "string") p.username = r.username;
  if (typeof r.avatar === "string") p.avatar = r.avatar;
  if (typeof r.color === "number") p.color = r.color;
  if (Array.isArray(r.roles)) p.roles = r.roles.map(Number);
  const nextOnline = typeof r.online === "boolean" ? r.online : (cur?.online ?? true);
  p.activity = nextOnline ? parseKookActivity(r) : undefined;
  Object.assign(p, applyPresenceFields(r, cur, nextOnline, accessRoles));
  return p;
}

export function onUserList(channelId: string, list: Raw[], meta?: Raw) {
  const m = session.members;
  if (!m || m.channelId !== channelId || !list.length) return;
  const accessRoles = session.access[m.guildId]?.data?.roles;
  let delta = 0;
  const byId = new Map(list.filter((r) => r?.id != null).map((r) => [String(r.id), r]));
  const items = m.items.map((x) => {
    const r = byId.get(x.id);
    if (!r) return x;
    const next = { ...x, ...memberPatch(r, x, accessRoles) };
    if (next.online !== x.online) delta += next.online ? 1 : -1;
    return next;
  });
  const sorted =
    guildPlatform(m.guildId) === "kook"
      ? sortKookMembers(items, accessRoles)
      : [...items.filter((x) => x.online), ...items.filter((x) => !x.online)];
  const nextOnline = typeof meta?.online_count === "number" ? Math.max(0, meta.online_count) : Math.max(0, m.online + delta);
  const nextOffline = typeof meta?.offline_count === "number" ? Math.max(0, meta.offline_count) : Math.max(0, m.offline - delta);
  setSession("members", { items: sorted, online: nextOnline, offline: nextOffline });
}

let memberSeq = 0;

export function ensureMembers(force = false): Promise<void> {
  const t = ui.target;
  if (t.kind !== "channel") {
    if (session.members) closeMembers();
    return Promise.resolve();
  }
  const key = memberKey(t.guildId, t.channelId);
  const cur = session.members;
  if (!force && cur?.key === key) return Promise.resolve();
  if (cur?.key !== key) {
    memberSeq++;
    pageOffsets = [];
    setSession("members", { key, guildId: t.guildId, channelId: t.channelId, items: [], page: 0, pageTotal: 1, total: 0, online: 0, offline: 0, groupCounts: undefined, loading: false, failed: false });
  }
  return refreshMembers();
}

export async function refreshMembers(silent = false): Promise<void> {
  const cur = session.members;
  if (!cur) return;
  if (silent && cur.loading) return;
  const { key, guildId, channelId } = cur;
  const pages = Math.min(Math.max(cur.page, 1), MEMBER_REFRESH_PAGES);
  const platform = guildPlatform(guildId);
  const gen = platformGen(platform);
  const my = ++memberSeq;
  const stale = () => gen !== platformGen(platform) || my !== memberSeq || session.members?.key !== key;
  if (!silent) setSession("members", { loading: true, failed: false });
  const items: MemberDto[] = [];
  const nextOffsets: number[] = [];
  let headCounts: Record<string, number> | undefined;
  let last;
  let completedHead = true;
  try {
    for (let p = 1; p <= pages; p++) {
      last = await api.members(guildId, channelId, p, scopedPlatform(platform));
      if (stale()) return;
      items.push(...last.items);
      headCounts = mergeGroupCounts(headCounts, last.groupCounts);
      nextOffsets.push(dedupeMembers(items).length);
      if (!last.items.length) {
        completedHead = false;
        break;
      }
      if (p >= last.pageTotal) {
        if (p < pages) completedHead = false;
        break;
      }
    }
  } catch {
    if (stale()) return;
    if (!silent) setSession("members", { loading: false, failed: true });
    return;
  }
  if (!last) return;
  const freshHead = dedupeMembers(items);
  const fullHead = completedHead && nextOffsets.length === pages;
  const latest = session.members;
  const preserveTail =
    fullHead && silent && latest && latest.key === key && latest.page > pages && last.pageTotal > pages;
  let mergedItems = freshHead;
  const preservedTailItems: MemberDto[] = [];
  let nextPage: number;
  if (preserveTail) {
    const keepPage = Math.min(latest.page, last.pageTotal);
    const seen = new Set(freshHead.map((m) => m.id));
    mergedItems = [...freshHead];
    const preservedOffsets: number[] = [];
    let prev = pageOffsets[pages - 1] ?? latest.items.length;
    for (let p = pages + 1; p <= keepPage; p++) {
      const end = Math.max(prev, pageOffsets[p - 1] ?? latest.items.length);
      for (const member of latest.items.slice(prev, end)) {
        if (!seen.has(member.id)) {
          seen.add(member.id);
          mergedItems.push(member);
          preservedTailItems.push(member);
        }
      }
      preservedOffsets.push(mergedItems.length);
      prev = end;
    }
    nextPage = keepPage;
    pageOffsets = [...nextOffsets, ...preservedOffsets];
  } else {
    nextPage = Math.max(1, Math.min(nextOffsets.length, Math.max(last.pageTotal, 1)));
    pageOffsets = nextOffsets.slice(0, nextPage);
  }
  const tailCounts = preserveTail ? pickGroupCounts(latest.groupCounts, preservedTailItems) : undefined;
  const mergedCounts = preserveTail ? mergeGroupCounts(tailCounts, headCounts) : headCounts;
  const counts = deriveCounts(last.total, last.online, last.offline, mergedCounts);
  setSession("members", {
    items: mergedItems,
    page: nextPage,
    pageTotal: Math.max(last.pageTotal, nextPage),
    total: last.total,
    online: counts.online,
    offline: counts.offline,
    groupCounts: mergedCounts,
    loading: false,
    failed: false,
  });
  subscribeMembers();
}

export function dedupeMembers(list: MemberDto[]): MemberDto[] {
  const seen = new Set<string>();
  return list.filter((m) => !seen.has(m.id) && (seen.add(m.id), true));
}

export async function loadMoreMembers(): Promise<void> {
  const cur = session.members;
  if (!cur || cur.loading || cur.failed || cur.page >= cur.pageTotal) return;
  const { key, guildId, channelId } = cur;
  const next = cur.page + 1;
  const platform = guildPlatform(guildId);
  const gen = platformGen(platform);
  const my = ++memberSeq;
  const stale = () => gen !== platformGen(platform) || my !== memberSeq || session.members?.key !== key;
  setSession("members", "loading", true);
  try {
    const r = await api.members(guildId, channelId, next, scopedPlatform(platform));
    if (stale()) return;
    const m = session.members;
    if (!m) return;
    const prevLen = m.items.length;
    const merged = dedupeMembers([...m.items, ...r.items]);
    const hasItems = r.items.length > 0;
    const nextPage = hasItems ? next : m.page;
    const nextPageTotal = hasItems ? Math.max(r.pageTotal, nextPage) : nextPage;
    if (hasItems) {
      const offsets = pageOffsets.slice(0, nextPage - 1);
      while (offsets.length < nextPage - 1) offsets.push(prevLen);
      offsets.push(merged.length);
      pageOffsets = offsets;
    } else {
      const offsets = pageOffsets.slice(0, nextPage);
      while (offsets.length < nextPage) offsets.push(merged.length);
      pageOffsets = offsets;
      setSession("members", {
        items: merged,
        page: nextPage,
        pageTotal: nextPageTotal,
        loading: false,
      });
      subscribeMembers();
      return;
    }
    const mergedCounts = mergeGroupCounts(m.groupCounts, r.groupCounts);
    const counts = deriveCounts(r.total, r.online, r.offline, mergedCounts);
    setSession("members", {
      items: merged,
      page: nextPage,
      pageTotal: nextPageTotal,
      total: r.total,
      online: counts.online,
      offline: counts.offline,
      groupCounts: mergedCounts,
      loading: false,
    });
    subscribeMembers();
  } catch {
    if (!stale()) setSession("members", { loading: false, failed: true });
  }
}

export function patchMember(guildId: string, userId: string, patch: Raw) {
  const m = session.members;
  if (!m || m.guildId !== guildId) return;
  const i = m.items.findIndex((x) => x.id === userId);
  if (i < 0) return;
  const cur = m.items[i];
  const accessRoles = session.access[guildId]?.data?.roles;
  const nextOnline = typeof patch.online === "boolean" ? patch.online : cur.online;
  const p: Partial<MemberDto> = {};
  if (typeof patch.nickname === "string") p.nickname = patch.nickname;
  if (typeof patch.username === "string") p.username = patch.username;
  if (typeof patch.avatar === "string") p.avatar = patch.avatar;
  if (typeof patch.online === "boolean") p.online = patch.online;
  const hasGame = "game" in patch;
  const hasMusic = "music" in patch;
  if (!nextOnline) {
    if (typeof patch.online === "boolean" || hasGame || hasMusic) p.activity = undefined;
  } else if (hasGame && hasMusic) {
    p.activity = parseKookActivity(patch);
  } else if (hasGame) {
    const nextGame = parseKookGame(patch.game);
    if (nextGame) p.activity = nextGame;
    else if (cur.activity?.kind !== "music") p.activity = undefined;
  } else if (hasMusic) {
    const nextMusic = parseKookMusic(patch.music);
    if (nextMusic) {
      if (cur.activity?.kind !== "game" && cur.activity?.kind !== "application") p.activity = nextMusic;
    } else if (cur.activity?.kind === "music") {
      p.activity = undefined;
    }
  }
  if (Array.isArray(patch.roles)) p.roles = patch.roles.map(Number);
  if (typeof patch.color === "number") p.color = patch.color;
  Object.assign(p, applyPresenceFields(patch, cur, nextOnline, accessRoles));
  const nextMember = { ...cur, ...p };
  const delta = nextOnline === cur.online ? 0 : nextOnline ? 1 : -1;
  const orderChanged = nextOnline !== cur.online || nextMember.hoistRoleId !== cur.hoistRoleId;
  if (orderChanged) {
    const items = m.items.map((x, idx) => (idx === i ? nextMember : x));
    const sorted = guildPlatform(guildId) === "kook" ? sortKookMembers(items, accessRoles) : items;
    setSession("members", {
      items: sorted,
      online: Math.max(0, m.online + delta),
      offline: Math.max(0, m.offline - delta),
    });
    return;
  }
  setSession("members", "items", i, p);
}

export function invalidateMembers(guildId: string) {
  if (session.members?.guildId === guildId) void ensureMembers(true);
}

export function dropSubscription() {
  subscribed = null;
}
