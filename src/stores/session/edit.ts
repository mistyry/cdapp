import { createStore, produce, reconcile } from "solid-js/store";
import { api, type Platform, type Raw } from "../../lib/api";
import { has, Perm } from "../../lib/perms";
import type { Message } from "../types";
import { isText, parseEmbeds, parseOopzStickers } from "../../lib/content";
import { isUnjoinedKookVoice, permsOf } from "./access";
import { rememberRefs } from "./convert";
import { deleted, fetchLogs, held, loading, markQuoteGone } from "./history";
import { guildOf, guildOfAny, isDmKey, platformGen, platformMeId, report, scopedPlatform, session, setSession } from "./state";

function keyContext(channelId: string): { platform: Platform; dmCode?: string; targetId?: string; guildId?: string } {
  if (isDmKey(channelId)) {
    const code = channelId.slice(3);
    const chat = session.dms.find((c) => c.code === code);
    return { platform: chat?.platform ?? "kook", dmCode: code, targetId: chat?.target.id };
  }
  const g = guildOfAny(channelId);
  return { platform: g?.platform ?? "kook", guildId: g?.id };
}

export function locateMsg(channelId: string, id: string): number {
  return session.messages[channelId]?.findIndex((m) => m.id === id) ?? -1;
}

export function patchMsg(channelId: string, id: string, f: (m: Message) => void) {
  const i = locateMsg(channelId, id);
  if (i >= 0) setSession("messages", channelId, i, produce(f));
  for (const m of held.get(channelId) ?? []) if (m.id === id) f(m);
  for (const log of fetchLogs.get(channelId) ?? []) log.push([id, f]);
}

export function removeMessage(channelId: string, id: string) {
  if (!channelId || !id) return;
  const gone = deleted.get(channelId) ?? new Set<string>();
  gone.add(id);
  deleted.set(channelId, gone);
  if (session.messages[channelId]) {
    if (locateMsg(channelId, id) >= 0) setSession("messages", channelId, (l) => l.filter((m) => m.id !== id));
    markQuoteGone(channelId, id);
  }
  const h = held.get(channelId);
  if (h) held.set(channelId, h.filter((m) => m.id !== id));
  const buf = loading.get(channelId);
  if (buf) loading.set(channelId, buf.filter((m) => m.id !== id));
}

export function onUpdated(channelId: string, id: string, body: Raw) {
  if (!channelId || !id) return;
  const at = Number(body.updated_at ?? 0) || Date.now();
  rememberRefs(body.kmarkdown);
  const hasEmbeds = body.embeds !== undefined;
  const nextEmbeds = hasEmbeds ? parseEmbeds(body.embeds) : undefined;
  const hasStickers = body.oopzStickers !== undefined;
  const nextStickers = hasStickers ? parseOopzStickers(body.oopzStickers) : undefined;
  patchMsg(channelId, id, (m) => {
    const nextContent = String(body.content ?? "");
    const changed = nextContent !== m.content;
    m.content = nextContent;
    m.updatedAt = at;
    if (hasEmbeds) m.embeds = nextEmbeds;
    else if (changed && isText(m.type)) m.embeds = undefined;
    if (hasStickers) m.oopzStickers = nextStickers;
  });
}

export function applyReaction(channelId: string, msgId: string, emoji: { id: string; name: string }, user: string, add: boolean) {
  if (!channelId || !msgId) return;
  const mine = Boolean(user) && user === platformMeId(keyContext(channelId).platform);
  patchMsg(channelId, msgId, (m) => {
    const list = m.reactions ?? [];
    let r = list.find((x) => x.id === emoji.id);
    if (!r) {
      if (!add) return;
      r = { id: emoji.id, name: emoji.name, count: 0, me: false, users: {} };
      list.push(r);
    }
    if (!user) {
      r.count += add ? 1 : -1;
    } else {
      const known = r.users[user];
      const settled = known !== undefined ? known === add : mine ? r.me === add : false;
      r.users[user] = add;
      if (mine) r.me = add;
      if (!settled) r.count += add ? 1 : -1;
    }
    m.reactions = list.filter((x) => x.count > 0);
  });
}

export function canEdit(channelId: string, m: Message): boolean {
  const ctx = keyContext(channelId);
  const me = platformMeId(ctx.platform);
  if (!me || m.author !== me || !isText(m.type)) return false;
  if (m.oopzAttachments?.length || m.interactImgs?.length) return false;
  if (m.oopzStickers && Object.keys(m.oopzStickers).length) return false;
  const isOopz = m.platform === "oopz" || ctx.platform === "oopz";
  if (isOopz && (m.content.includes("![IMAGE") || m.content.includes("![STICKER]"))) {
    return false;
  }
  return isDmKey(channelId) || (Boolean(guildOf(channelId)) && !isUnjoinedKookVoice(channelId));
}

export function canDelete(channelId: string, m: Message): boolean {
  const me = platformMeId(keyContext(channelId).platform);
  if (!me) return false;
  if (isDmKey(channelId)) return m.author === me;
  if (!guildOf(channelId) || isUnjoinedKookVoice(channelId)) return false;
  if (m.author === me) return true;
  const p = permsOf(channelId);
  return p !== null && has(p, Perm.MANAGE_MESSAGES);
}

export function canReact(channelId: string): boolean {
  const me = platformMeId(keyContext(channelId).platform);
  if (!me) return false;
  if (isDmKey(channelId)) return true;
  if (isUnjoinedKookVoice(channelId)) return false;
  const p = permsOf(channelId);
  return p !== null && has(p, Perm.REACT);
}

export const findMsg = (channelId: string, id: string) => session.messages[channelId]?.find((m) => m.id === id);

export async function editMessage(channelId: string, id: string, content: string): Promise<boolean> {
  const ctx = keyContext(channelId);
  const me = platformMeId(ctx.platform);
  const m = findMsg(channelId, id);
  if (m && isDmKey(channelId) && m.author !== me) {
    setSession("error", "私信中不能编辑对方的消息");
    return false;
  }
  if (!m || m.pending || !canEdit(channelId, m) || !content.trim()) return false;
  if (content === m.content) return true;
  const gen = platformGen(ctx.platform);
  const p = scopedPlatform(m.platform ?? ctx.platform);
  const old = {
    content: m.content,
    updatedAt: m.updatedAt,
    embeds: m.embeds ? m.embeds.map((e) => ({ ...e })) : undefined,
  };
  patchMsg(channelId, id, (x) => {
    x.content = content;
    x.pending = "editing";
    if (isText(x.type)) x.embeds = undefined;
  });
  try {
    if (isDmKey(channelId)) {
      const dmCtx = p || m.rawTimestamp ? { channelId: ctx.dmCode, targetId: ctx.targetId, rawTimestamp: m.rawTimestamp, platform: p } : undefined;
      await api.updateDmMessage(id, content, dmCtx);
    } else {
      const chCtx = p || m.rawTimestamp ? { guildId: m.guildId ?? ctx.guildId, channelId, rawTimestamp: m.rawTimestamp, platform: p } : undefined;
      await api.updateMessage(id, content, chCtx);
    }
    if (gen !== platformGen(ctx.platform)) return false;
    patchMsg(channelId, id, (x) => {
      x.pending = undefined;
      if (x.updatedAt === old.updatedAt) x.updatedAt = Date.now();
    });
    return true;
  } catch (e) {
    if (gen !== platformGen(ctx.platform)) return false;
    patchMsg(channelId, id, (x) => {
      x.pending = undefined;
      if (x.updatedAt === old.updatedAt && x.content === content) {
        x.content = old.content;
        x.embeds = old.embeds;
      }
    });
    report(e);
    return false;
  }
}

export async function deleteMessage(channelId: string, id: string): Promise<boolean> {
  const ctx = keyContext(channelId);
  const me = platformMeId(ctx.platform);
  const m = findMsg(channelId, id);
  if (m && isDmKey(channelId) && m.author !== me) {
    setSession("error", "私信中不能删除对方的消息");
    return false;
  }
  if (!m || m.pending || !canDelete(channelId, m)) return false;
  const gen = platformGen(ctx.platform);
  const p = scopedPlatform(m.platform ?? ctx.platform);
  patchMsg(channelId, id, (x) => void (x.pending = "deleting"));
  try {
    if (isDmKey(channelId)) {
      const dmCtx = p || m.rawTimestamp ? { channelId: ctx.dmCode, targetId: ctx.targetId, rawTimestamp: m.rawTimestamp, platform: p } : undefined;
      await api.deleteDmMessage(id, dmCtx);
    } else {
      const chCtx = p || m.rawTimestamp ? { guildId: m.guildId ?? ctx.guildId, channelId, rawTimestamp: m.rawTimestamp, platform: p } : undefined;
      await api.deleteMessage(id, chCtx);
    }
    if (gen !== platformGen(ctx.platform)) return false;
    removeMessage(channelId, id);
    return true;
  } catch (e) {
    if (gen !== platformGen(ctx.platform)) return false;
    patchMsg(channelId, id, (x) => void (x.pending = undefined));
    report(e);
    return false;
  }
}

const [reactState, setReactState] = createStore<Record<string, "pending" | "failed" | undefined>>({});
const failTimers = new Map<string, ReturnType<typeof setTimeout>>();
const rkey = (channelId: string, msgId: string, emoji: string) => `${channelId}/${msgId}/${emoji}`;
export const isReacting = (channelId: string, msgId: string, emoji: string) => reactState[rkey(channelId, msgId, emoji)] === "pending";
export const reactFailed = (channelId: string, msgId: string, emoji: string) => reactState[rkey(channelId, msgId, emoji)] === "failed";

export async function toggleReaction(channelId: string, msgId: string, emoji: { id: string; name: string }, add?: boolean): Promise<boolean> {
  const ctx = keyContext(channelId);
  const me = platformMeId(ctx.platform);
  const m = findMsg(channelId, msgId);
  const key = rkey(channelId, msgId, emoji.id);
  if (!me || !m || m.pending === "deleting" || reactState[key] === "pending" || !canReact(channelId)) return false;
  const want = add ?? !m.reactions?.find((r) => r.id === emoji.id)?.me;
  const gen = platformGen(ctx.platform);
  const p = scopedPlatform(m.platform ?? ctx.platform);
  clearTimeout(failTimers.get(key));
  failTimers.delete(key);
  setReactState(key, "pending");
  applyReaction(channelId, msgId, emoji, me, want);
  try {
    if (isDmKey(channelId)) {
      const dmCtx = p ? { channelId: ctx.dmCode, targetId: ctx.targetId, anchorId: m.author || me, platform: p } : undefined;
      await api.dmReaction(msgId, emoji.id, want, dmCtx);
    } else {
      const chCtx = p ? { guildId: m.guildId ?? ctx.guildId, channelId, anchorId: m.author || me, platform: p } : undefined;
      await api.reaction(msgId, emoji.id, want, chCtx);
    }
    if (gen !== platformGen(ctx.platform)) return false;
    setReactState(key, undefined);
    return true;
  } catch (e) {
    if (gen !== platformGen(ctx.platform)) return false;
    applyReaction(channelId, msgId, emoji, me, !want);
    setReactState(key, "failed");
    failTimers.set(key, setTimeout(() => {
      failTimers.delete(key);
      if (reactState[key] === "failed") setReactState(key, undefined);
    }, 4000));
    report(e);
    return false;
  }
}

export function resetEdit() {
  for (const t of failTimers.values()) clearTimeout(t);
  failTimers.clear();
  setReactState(reconcile({}));
}
