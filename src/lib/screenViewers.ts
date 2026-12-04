import type { MemberDto, ShareViewer } from "./api";
import type { VoiceUser } from "../stores/types";
import type { VoicePeer } from "../stores/voice";

export type ResolvedViewer = {
  id: string;
  name: string;
  avatar: string;
};

export type ViewerMe = Pick<VoicePeer, "id" | "name" | "avatar"> & {
  pid?: string;
  commonId?: string;
};

export type ViewerChannelUser = Pick<VoiceUser, "id" | "name" | "avatar" | "pid" | "commonId">;
export type ViewerMember = Pick<MemberDto, "id" | "nickname" | "username" | "avatar" | "pid" | "commonId">;

export type ViewerLookupSources = {
  me?: ViewerMe | null;
  peers: readonly Pick<VoicePeer, "id" | "name" | "avatar">[];
  channelUsers?: readonly ViewerChannelUser[];
  members?: readonly ViewerMember[];
};

export type PopRect = {
  left: number;
  bottom: number;
  width: number;
  maxHeight: number;
};

export const MAX_VIEWER_AVATARS = 8;
export const VIEWER_AVATAR_SIZE = 24;
export const VIEWER_AVATAR_GAP = 4;
export const VIEWER_STRIP_GAP = 6;

const nonEmpty = (s: string | null | undefined) => {
  const t = s?.trim();
  return t ? t : "";
};

const addAlias = (map: Map<string, string>, alias: string | null | undefined, uid: string) => {
  const key = nonEmpty(alias);
  if (key && !map.has(key)) map.set(key, uid);
};

const pickDisplayName = (candidates: readonly (string | null | undefined)[], placeholders: ReadonlySet<string>): string => {
  let fallback = "";
  for (const raw of candidates) {
    const name = nonEmpty(raw);
    if (!name || name === "未知用户") continue;
    if (placeholders.has(name)) {
      if (!fallback) fallback = name;
      continue;
    }
    return name;
  }
  return fallback || "未知用户";
};

export function resolveViewerList(
  raw: readonly ShareViewer[],
  excludeId: string,
  sources: ViewerLookupSources,
): ResolvedViewer[] {
  const peerMap = new Map<string, Pick<VoicePeer, "id" | "name" | "avatar">>();
  for (const p of sources.peers) {
    if (p.id && !peerMap.has(p.id)) peerMap.set(p.id, p);
  }
  const chMap = new Map<string, ViewerChannelUser>();
  const aliasToId = new Map<string, string>();
  if (sources.me?.id) {
    addAlias(aliasToId, sources.me.pid, sources.me.id);
    addAlias(aliasToId, sources.me.commonId, sources.me.id);
  }
  for (const u of sources.channelUsers ?? []) {
    if (!u.id) continue;
    if (!chMap.has(u.id)) chMap.set(u.id, u);
    addAlias(aliasToId, u.pid, u.id);
    addAlias(aliasToId, u.commonId, u.id);
  }
  const memberMap = new Map<string, ViewerMember>();
  for (const m of sources.members ?? []) {
    if (!m.id) continue;
    if (!memberMap.has(m.id)) memberMap.set(m.id, m);
    addAlias(aliasToId, m.pid, m.id);
    addAlias(aliasToId, m.commonId, m.id);
  }

  const trimmedExclude = nonEmpty(excludeId);
  const canonicalExclude = trimmedExclude ? (aliasToId.get(trimmedExclude) ?? trimmedExclude) : "";
  const seen = new Set<string>();
  const out: ResolvedViewer[] = [];
  for (const item of raw) {
    const rawId = nonEmpty(item.id);
    if (!rawId) continue;
    const id = aliasToId.get(rawId) ?? rawId;
    if ((canonicalExclude && id === canonicalExclude) || seen.has(id)) continue;
    seen.add(id);

    const me = sources.me && sources.me.id === id ? sources.me : undefined;
    const peer = peerMap.get(id);
    const chUser = chMap.get(id);
    const member = memberMap.get(id);

    const placeholders = new Set<string>([id, rawId]);
    if (id.length >= 8) placeholders.add(id.slice(0, 8));
    if (rawId.length >= 8) placeholders.add(rawId.slice(0, 8));
    for (const k of [me?.pid, me?.commonId, chUser?.pid, chUser?.commonId, member?.pid, member?.commonId]) {
      const v = nonEmpty(k);
      if (v) placeholders.add(v);
    }

    const name = pickDisplayName(
      [me?.name, peer?.name, chUser?.name, member?.nickname, member?.username, item.name],
      placeholders,
    );
    const avatar =
      nonEmpty(me?.avatar) ||
      nonEmpty(peer?.avatar) ||
      nonEmpty(chUser?.avatar) ||
      nonEmpty(member?.avatar) ||
      nonEmpty(item.avatar) ||
      "";
    out.push({ id, name, avatar });
  }
  return out;
}

export function viewerCountText(count: number, limit: number): string {
  return limit > 0 ? `${count}/${limit}` : `${count}`;
}

export function viewerTitleText(count: number, limit: number): string {
  return `观众 ${viewerCountText(count, limit)}`;
}

export function fitViewerAvatars(availablePx: number, totalViewers: number): number {
  if (totalViewers <= 0 || availablePx < VIEWER_AVATAR_SIZE) return 0;
  const slots = Math.floor((availablePx + VIEWER_AVATAR_GAP) / (VIEWER_AVATAR_SIZE + VIEWER_AVATAR_GAP));
  return Math.max(0, Math.min(MAX_VIEWER_AVATARS, totalViewers, slots));
}

export function placeViewerPop(
  trigger: { left: number; top: number; width: number },
  viewport: { width: number; height: number },
  preferredWidth = 228,
  gap = 8,
  margin = 8,
  preferredMaxHeight = 280,
  topInset = 0,
): PopRect {
  const topBound = topInset + margin;
  const width = Math.min(preferredWidth, Math.max(140, viewport.width - margin * 2));
  const maxLeft = Math.max(margin, viewport.width - margin - width);
  const left = Math.min(Math.max(trigger.left, margin), maxLeft);
  const bottom = Math.min(
    Math.max(viewport.height - trigger.top + gap, margin),
    Math.max(margin, viewport.height - topBound - 64),
  );
  const availAbove = viewport.height - bottom - topBound;
  const maxHeight = Math.max(64, Math.min(preferredMaxHeight, availAbove));
  return { left, bottom, width, maxHeight };
}
