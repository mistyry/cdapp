import { api, type Platform } from "../../lib/api";
import {
  categoryCaps,
  channelCaps,
  channelPerms,
  checkPerms,
  guildCaps,
  type ChannelCaps,
  type GuildCaps,
  type PermCheck,
} from "../../lib/perms";
import type { Channel, Group, Guild } from "../types";
import { ui, setUi, NONE, type Target } from "../ui";
import { closeViewer, pauseActiveAudio } from "../mediaViewer";
import { closeUserCard } from "../userCard";
import { createStore } from "solid-js/store";
import { joinVoice, revokeVoice, setPasswordHandler, voice, voiceActive } from "../voice";
import { dmOf } from "./dm";
import { reloadChannels, selectChannel } from "./nav";
import { channelById, dmKey, guildById, guildOf, guildPlatform, platformGen, platformMeId, report, scopedPlatform, session, setSession, st } from "./state";

export function canSend(t: Target = ui.target): boolean {
  if (t.kind === "dm") {
    const c = dmOf(t.chatId);
    if (!c || !c.target.id || c.target.system) return false;
    return Boolean(platformMeId(c.platform ?? "kook"));
  }
  if (t.kind !== "channel") return false;
  if (!platformMeId(guildPlatform(t.guildId))) return false;
  return Boolean(guildOf(t.channelId)) && sendBlock(t) === null;
}

export function msgKey(t: Target): string {
  return t.kind === "channel" ? t.channelId : t.kind === "dm" ? dmKey(t.chatId) : "";
}

export const accessLoads = new Map<string, { seq: number; p: Promise<boolean> }>();
let accessSeq = 0;
export function loadAccess(guildId: string, fresh = false): Promise<boolean> {
  const running = accessLoads.get(guildId);
  if (running && !fresh) return running.p;
  const platform = guildPlatform(guildId);
  const gen = platformGen(platform);
  const seq = ++accessSeq;
  if (session.access[guildId]?.status !== "ready") setSession("access", guildId, { status: "loading" });
  const latest = () => gen === platformGen(platform) && accessLoads.get(guildId)?.seq === seq;
  const p = api.guildAccess(guildId, scopedPlatform(platform)).then(
    (data) => {
      if (!latest()) return gen === platformGen(platform);
      setSession("access", guildId, { status: "ready", data });
      leaveHidden(guildId);
      return true;
    },
    (e) => {
      if (!latest()) return false;
      if (session.access[guildId]?.status !== "ready") setSession("access", guildId, { status: "failed" });
      if (ui.view === guildId) report(e);
      return false;
    },
  ).finally(() => {
    if (accessLoads.get(guildId)?.seq === seq) accessLoads.delete(guildId);
  });
  accessLoads.set(guildId, { seq, p });
  return p;
}

export function isUnjoinedKookVoice(channelId: string): boolean {
  const hit = channelById(channelId);
  if (!hit || hit.channel.type !== "voice") return false;
  if (guildPlatform(hit.guildId) !== "kook") return false;
  return !(voiceActive() && voice.channelId === channelId);
}

export function canOpenChat(g: Guild, c: Channel): boolean {
  if (c.type === "text") return true;
  if (c.type !== "voice") return false;
  return (g.platform ?? "kook") === "oopz" || (voiceActive() && voice.channelId === c.id);
}

export function leaveHidden(guildId?: string) {
  purgeHidden(guildId);
  const vc = voice.channelId;
  if (vc && voiceActive() && voiceBlock(vc) === "denied") void revokeVoice();
  const t = ui.target;
  if (t.kind !== "channel") return;
  if (guildId && t.guildId !== guildId) return;
  if (readable(t.channelId)) return;
  const g = guildById(t.guildId);
  const platform = g?.platform ?? "kook";
  const all = g ? g.groups.flatMap((grp) => grp.channels).filter((c) => canOpenChat(g, c) && readableIn(g.id, platform, c)) : [];
  const next = all.find((c) => c.type === "text") ?? all[0];
  if (next) void selectChannel(next.id);
  else {
    st.epoch++;
    closeUserCard(false);
    closeViewer();
    pauseActiveAudio();
    setUi({ target: NONE });
  }
}

export function guildCapsOf(guildId: string): GuildCaps | null {
  const a = session.access[guildId];
  const platform = guildPlatform(guildId);
  if (a?.status !== "ready" || !a.data || !platformMeId(platform)) return null;
  return guildCaps(platform, a.data);
}

export function channelCapsIn(guildId: string, platform: Platform, ch: Channel): ChannelCaps | null {
  const a = session.access[guildId];
  const meId = platformMeId(platform);
  if (a?.status !== "ready" || !a.data || !meId) return null;
  return channelCaps(platform, a.data, meId, ch);
}

export function channelCapsOf(channelId: string): ChannelCaps | null {
  const hit = channelById(channelId);
  if (!hit) return null;
  return channelCapsIn(hit.guildId, guildPlatform(hit.guildId), hit.channel);
}

export function categoryCapsIn(guildId: string, platform: Platform, grp: Group): ChannelCaps | null {
  const a = session.access[guildId];
  const meId = platformMeId(platform);
  if (a?.status !== "ready" || !a.data || !meId) return null;
  return categoryCaps(platform, a.data, meId, grp);
}

export function canManageAnyChannel(guildId: string): boolean {
  const g = guildById(guildId);
  const gc = guildCapsOf(guildId);
  if (!g || !gc) return false;
  if (gc.manageCategories || gc.manageChannels) return true;
  const platform = g.platform ?? "kook";
  for (const grp of g.groups) {
    if (!grp.loose) {
      const grpCaps = categoryCapsIn(guildId, platform, grp);
      if (grpCaps && (grpCaps.canEdit || grpCaps.canDelete || grpCaps.canManagePermissions)) return true;
    }
    for (const c of grp.channels) {
      const cCaps = channelCapsIn(guildId, platform, c);
      if (cCaps && (cCaps.canEdit || cCaps.canDelete || cCaps.canManagePermissions)) return true;
    }
  }
  return false;
}

export function channelPermsIn(guildId: string, platform: Platform, ch: Channel): number | null {
  const a = session.access[guildId];
  const meId = platformMeId(platform);
  if (a?.status !== "ready" || !a.data || !meId) return null;
  return channelPerms(a.data, meId, ch.overwrites, ch.userOverwrites);
}

export function visibleIn(guildId: string, platform: Platform, ch: Channel): boolean {
  const caps = channelCapsIn(guildId, platform, ch);
  if (platform === "oopz") return caps !== null;
  return caps !== null && caps.canView;
}

function isInOopzVoiceRoom(platform: Platform, ch: Channel): boolean {
  return (
    platform === "oopz" &&
    ch.type === "voice" &&
    voice.channelId === ch.id &&
    voiceActive() &&
    voice.phase !== "connecting"
  );
}

export function readableIn(guildId: string, platform: Platform, ch: Channel): boolean {
  if (isInOopzVoiceRoom(platform, ch)) return true;
  const caps = channelCapsIn(guildId, platform, ch);
  return caps !== null && caps.canView;
}

export function voiceBlockIn(guildId: string, platform: Platform, ch: Channel): null | "loading" | "failed" | "denied" {
  if (isInOopzVoiceRoom(platform, ch)) return null;
  const st = session.access[guildId]?.status;
  if (st === "failed") return "failed";
  const caps = channelCapsIn(guildId, platform, ch);
  if (caps === null) return st === "ready" ? "denied" : "loading";
  return caps.canConnectVoice ? null : "denied";
}

export function permsOf(channelId: string): number | null {
  const hit = channelById(channelId);
  if (!hit) return null;
  return channelPermsIn(hit.guildId, guildPlatform(hit.guildId), hit.channel);
}

export async function checkChannelPerms(channelId: string, fresh = false): Promise<(PermCheck & { channelId: string; guildId: string; name: string }) | null> {
  const hit = channelById(channelId);
  if (!hit) return null;
  if (fresh || session.access[hit.guildId]?.status !== "ready") await loadAccess(hit.guildId, fresh);
  const a = session.access[hit.guildId];
  const cur = channelById(channelId);
  const platform = guildPlatform(hit.guildId);
  const meId = platformMeId(platform);
  if (!cur || a?.status !== "ready" || !a.data || !meId) return null;
  const r = checkPerms(a.data, meId, cur.channel.overwrites, cur.channel.userOverwrites);
  return { ...r, channelId, guildId: cur.guildId, name: cur.channel.name };
}

export function visible(c: Channel): boolean {
  const hit = channelById(c.id);
  if (!hit) return false;
  return visibleIn(hit.guildId, guildPlatform(hit.guildId), hit.channel);
}

export function readable(channelId: string): boolean {
  const hit = channelById(channelId);
  if (!hit) return false;
  return readableIn(hit.guildId, guildPlatform(hit.guildId), hit.channel);
}

export function denied(channelId: string): boolean {
  const caps = channelCapsOf(channelId);
  return caps !== null && !caps.canView;
}

function purgeHidden(guildId?: string) {
  const guilds = guildId ? [guildById(guildId)].filter((g): g is Guild => Boolean(g)) : session.guilds;
  for (const g of guilds) {
    if (session.access[g.id]?.status !== "ready") continue;
    const platform = g.platform ?? "kook";
    for (const grp of g.groups) {
      for (const c of grp.channels) {
        if (visibleIn(g.id, platform, c)) continue;
        if (session.messages[c.id]) setSession("messages", c.id, undefined!);
        if (session.history[c.id]) setSession("history", c.id, undefined!);
        if (session.unread[c.id]) setSession("unread", c.id, undefined!);
      }
    }
  }
}

export function accessState(guildId: string): "loading" | "failed" | "ready" {
  return session.access[guildId]?.status ?? "loading";
}

export function voiceBlock(channelId: string): null | "loading" | "failed" | "denied" {
  const hit = channelById(channelId);
  if (!hit) return "denied";
  return voiceBlockIn(hit.guildId, guildPlatform(hit.guildId), hit.channel);
}

const lastAccess = new Map<string, number>();
export const ACCESS_TTL = 30_000;
export function refreshAccess(guildId: string): Promise<boolean> {
  const running = accessLoads.get(guildId);
  if (running) return running.p;
  if (Date.now() - (lastAccess.get(guildId) ?? 0) < ACCESS_TTL) return Promise.resolve(session.access[guildId]?.status === "ready");
  lastAccess.set(guildId, Date.now());
  return loadAccess(guildId, true);
}

export const [pwPrompt, setPwPrompt] = createStore<{ channelId: string; error: string | null }>({ channelId: "", error: null });

let enterSeq = 0;
export async function enterVoice(channelId: string, password: string | null = null, platformHint?: Platform): Promise<void> {
  const gens = { kook: st.account, oopz: st.oopzAccount };
  const my = ++enterSeq;
  const stale = () => gens.kook !== st.account || gens.oopz !== st.oopzAccount || my !== enterSeq;
  if (!channelById(channelId)) {
    const hint = platformHint ?? (ui.view && ui.view !== "__dm__" ? guildPlatform(ui.view) : undefined);
    const viewPlatform = hint ? scopedPlatform(hint) : undefined;
    const gid = await api.channelGuild(channelId, viewPlatform).catch(() => "");
    if (stale()) return;
    if (gid && session.guilds.some((g) => g.id === gid)) await reloadChannels(gid);
    if (stale()) return;
  }
  const hit = channelById(channelId);
  if (hit) {
    await refreshAccess(hit.guildId);
    if (stale()) return;
    if (voiceBlock(channelId) !== null && voiceBlock(channelId) !== "denied") await loadAccess(hit.guildId, true);
    if (stale()) return;
    const block = voiceBlock(channelId);
    if (block) {
      if (pwPrompt.channelId === channelId) setPwPrompt({ channelId: "", error: null });
      return void report(block === "denied" ? "没有连接该语音频道的权限" : "无法取得频道权限");
    }
  }
  setPwPrompt({ channelId: "", error: null });
  lastPassword = { channelId, used: Boolean(password) };
  await joinVoice(channelId, password, platformHint);
}

let lastPassword = { channelId: "", used: false };
setPasswordHandler((channelId) => {
  if (channelId !== lastPassword.channelId || voice.channelId !== channelId) return;
  setPwPrompt({ channelId, error: lastPassword.used ? "密码错误" : null });
});

export function cancelPassword() {
  enterSeq++;
  lastPassword = { channelId: "", used: false };
  setPwPrompt({ channelId: "", error: null });
}

export type SendBlockReason = "loading" | "failed" | "denied" | "voice" | "none";

export const SEND_BLOCK_TEXT: Record<SendBlockReason, string> = {
  loading: "正在确认发送权限",
  failed: "无法确认发送权限",
  denied: "此频道为只读",
  voice: "加入语音频道后才能发言",
  none: "无法在此发送消息",
};

export function sendBlock(t: Target = ui.target): null | SendBlockReason {
  if (t.kind !== "channel") return "none";
  const st = session.access[t.guildId]?.status;
  if (st === "failed") return "failed";
  const caps = channelCapsOf(t.channelId);
  if (caps === null) return st === "ready" ? "none" : "loading";
  if (!caps.canSend) return "denied";
  if (isUnjoinedKookVoice(t.channelId)) return "voice";
  return null;
}

export function resetAccess() {
  accessLoads.clear();
  lastAccess.clear();
  enterSeq++;
  lastPassword = { channelId: "", used: false };
  setPwPrompt({ channelId: "", error: null });
}
