import { produce, reconcile } from "solid-js/store";
import { api, type Platform, type UnreadDto } from "../../lib/api";
import type { Unread } from "../types";
import { ui, currentChannelId } from "../ui";
import { readDm } from "./dm";
import { SEEN_LIMIT } from "./gateway";
import { denied, isUnjoinedKookVoice } from "./access";
import { channelPlatform, guildOfAny, guildPlatform, platformGen, report, scopedPlatform, session, setSession, st } from "./state";

export const latestAt = new Map<string, number>();
export const readUpTo = new Map<string, number>();

export function noteUnread(channelId: string, guildId: string, at: number, mentions: number) {
  if (denied(channelId)) return;
  const cur = session.unread[channelId];
  if (at && at <= Math.max(cur?.readAt ?? 0, readUpTo.get(channelId) ?? 0)) return;
  if (mentions > 0 && !firstMention(`${channelId}:${at}`)) mentions = 0;
  latestAt.set(channelId, Math.max(latestAt.get(channelId) ?? 0, at));
  for (const s of Object.values(unreadSyncs)) s?.touched.add(channelId);
  setSession("unread", channelId, {
    guildId: guildId || cur?.guildId || guildOfAny(channelId)?.id || "",
    unread: true, mentions: (cur?.mentions ?? 0) + mentions, readAt: cur?.readAt ?? 0,
  });
  if (channelId === currentChannelId() && reading()) readCurrent();
}

export const mentionSeen = new Set<string>();
export function firstMention(key: string): boolean {
  if (mentionSeen.has(key)) return false;
  mentionSeen.add(key);
  if (mentionSeen.size > SEEN_LIMIT) mentionSeen.delete(mentionSeen.values().next().value!);
  return true;
}

export function noteRead(channelId: string, time: number) {
  readUpTo.set(channelId, Math.max(readUpTo.get(channelId) ?? 0, time));
  const cur = session.unread[channelId];
  for (const s of Object.values(unreadSyncs)) s?.read.set(channelId, Math.max(s.read.get(channelId) ?? 0, time));
  if (!cur) return;
  if ((latestAt.get(channelId) ?? 0) > time) return setSession("unread", channelId, "readAt", Math.max(cur.readAt, time));
  setSession("unread", produce((u: Record<string, Unread>) => void delete u[channelId]));
}

type UnreadSyncEntry = { touched: Set<string>; read: Map<string, number> };
const unreadSyncs: Partial<Record<Platform | "all", UnreadSyncEntry>> = {};

export async function syncUnread(platform?: Platform): Promise<boolean> {
  const key = platform ?? "all";
  const gens = { kook: st.account, oopz: st.oopzAccount };
  const still = () =>
    platform === "oopz"
      ? gens.oopz === st.oopzAccount
      : platform === "kook"
        ? gens.kook === st.account
        : gens.kook === st.account && gens.oopz === st.oopzAccount;
  const mine: UnreadSyncEntry = { touched: new Set<string>(), read: new Map<string, number>() };
  unreadSyncs[key] = mine;
  let list: UnreadDto[];
  try {
    list = await api.unread(undefined, platform ? scopedPlatform(platform) : undefined);
  } catch (e) {
    if (still()) report(e);
    if (unreadSyncs[key] === mine) delete unreadSyncs[key];
    return false;
  }
  const same = still();
  if (!same || unreadSyncs[key] !== mine) return same;
  delete unreadSyncs[key];
  if (!Array.isArray(list)) return false;
  const next: Record<string, Unread> = {};
  if (platform) {
    for (const [cid, cur] of Object.entries(session.unread)) {
      if (guildPlatform(cur.guildId) !== platform) next[cid] = cur;
    }
  }
  for (const u of list) {
    if (u.unread || u.mentions > 0) next[u.channelId] = { guildId: u.guildId, unread: u.unread, mentions: u.mentions, readAt: u.readAt };
  }
  for (const id of mine.touched) {
    const local = session.unread[id];
    if (local && (!platform || guildPlatform(local.guildId) === platform)) {
      next[id] = { ...local, mentions: Math.max(local.mentions, next[id]?.mentions ?? 0) };
    }
  }
  for (const [id, time] of mine.read) {
    if (next[id] && (!platform || guildPlatform(next[id].guildId) === platform) && (latestAt.get(id) ?? 0) <= time) {
      delete next[id];
    }
  }
  for (const id of Object.keys(next)) if (denied(id)) delete next[id];
  setSession("unread", reconcile(next));
  readCurrent();
  return true;
}

export async function loadUnread(platform: Platform): Promise<boolean> {
  const gen = platformGen(platform);
  try {
    const list = await api.unread(undefined, scopedPlatform(platform));
    if (gen !== platformGen(platform) || !Array.isArray(list)) return false;
    const next = { ...session.unread };
    for (const [cid, cur] of Object.entries(next)) {
      if (guildPlatform(cur.guildId) === platform) delete next[cid];
    }
    for (const u of list) {
      if (u.unread || u.mentions > 0) next[u.channelId] = { guildId: u.guildId, unread: u.unread, mentions: u.mentions, readAt: u.readAt };
    }
    for (const id of Object.keys(next)) if (denied(id)) delete next[id];
    setSession("unread", reconcile(next));
    readCurrent();
    return true;
  } catch {
    return false;
  }
}

export function guildUnread(guildId: string): { unread: boolean; mentions: number } {
  let unread = false;
  let mentions = 0;
  for (const u of Object.values(session.unread)) {
    if (u.guildId !== guildId) continue;
    unread ||= u.unread;
    mentions += u.mentions;
  }
  return { unread, mentions };
}

export function windowActive(): boolean {
  if (typeof document === "undefined") return true;
  return document.visibilityState === "visible" && document.hasFocus();
}

export const reading = () => windowActive() && !ui.settings && ui.atBottom;

export const marking = new Map<string, number>();

export function readCurrent() {
  if (ui.target.kind === "dm") return readDm(ui.target.chatId);
  const channelId = currentChannelId();
  if (!channelId || !reading() || session.history[channelId]?.newer || isUnjoinedKookVoice(channelId)) return;
  const platform = channelPlatform(channelId);
  const cur = session.unread[channelId];
  const last = [...(session.messages[channelId] ?? [])].reverse().find((m) => !m.id.startsWith("local-"));
  const emptyOopzUnread = !last && platform === "oopz" && Boolean(cur?.unread) && session.messages[channelId]?.length === 0;
  if (!last && !emptyOopzUnread) return;
  const msgId = last ? (last.rongId ?? last.id) : "0";
  const createAt = last ? last.createAt : Date.now();
  if (!cur && (latestAt.get(channelId) ?? 0) <= (readUpTo.get(channelId) ?? 0)) return;
  if ((marking.get(channelId) ?? -1) >= createAt) return;
  marking.set(channelId, createAt);
  const gen = platformGen(platform);
  const p = scopedPlatform(platform);
  const ctx = p ? { guildId: cur?.guildId ?? guildOfAny(channelId)?.id, platform: p } : undefined;
  api.markRead(channelId, msgId, createAt, ctx).then(
    () => {
      if (gen !== platformGen(platform)) return;
      if (marking.get(channelId) === createAt) marking.delete(channelId);
      noteRead(channelId, createAt);
    },
    () => {
      if (gen === platformGen(platform) && marking.get(channelId) === createAt) marking.delete(channelId);
    },
  );
}

export function resetUnread() {
  for (const k of Object.keys(unreadSyncs) as Array<keyof typeof unreadSyncs>) delete unreadSyncs[k];
  marking.clear();
  latestAt.clear();
  readUpTo.clear();
  mentionSeen.clear();
}
