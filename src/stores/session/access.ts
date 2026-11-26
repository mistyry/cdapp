import { api, type Platform } from "../../lib/api";
import { channelPerms, checkPerms, has, Perm, type GuildAccess, type PermCheck, type UserOverwrite } from "../../lib/perms";
import type { Channel, Guild } from "../types";
import { ui, setUi, NONE, type Target } from "../ui";
import { closeViewer, pauseActiveAudio } from "../mediaViewer";
import { createStore } from "solid-js/store";
import { joinVoice, revokeVoice, setPasswordHandler, voice, voiceActive } from "../voice";
import { dmOf } from "./dm";
import { reloadChannels, selectChannel } from "./nav";
import { channelById, channelPlatform, dmKey, guildOf, guildPlatform, platformGen, platformMeId, report, scopedPlatform, session, setSession, st } from "./state";

function effectiveUserOverwrites(platform: Platform, a: GuildAccess, ch: Channel, meId: string): UserOverwrite[] {
  const base = ch.userOverwrites ?? [];
  if (platform !== "oopz" || !ch.secret) return base;
  if (!(a.privateChannels ?? []).includes(ch.id)) return base;
  return [...base, { userId: meId, allow: Perm.VIEW | Perm.VOICE_CONNECT, deny: 0 }];
}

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
      leaveHidden();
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

export function leaveHidden() {
  purgeHidden();
  const vc = voice.channelId;
  if (vc && voiceActive() && voiceBlock(vc) === "denied") void revokeVoice();
  const t = ui.target;
  if (t.kind !== "channel") return;
  if (readable(t.channelId)) return;
  const g = session.guilds.find((x) => x.id === t.guildId);
  const all = g ? g.groups.flatMap((grp) => grp.channels).filter((c) => canOpenChat(g, c) && readable(c.id)) : [];
  const next = all.find((c) => c.type === "text") ?? all[0];
  if (next) void selectChannel(next.id);
  else {
    st.epoch++;
    closeViewer();
    pauseActiveAudio();
    setUi({ target: NONE });
  }
}

export function permsOf(channelId: string): number | null {
  const hit = channelById(channelId);
  const a = hit && session.access[hit.guildId];
  const platform = hit ? guildPlatform(hit.guildId) : "kook";
  const meId = platformMeId(platform);
  if (!hit || a?.status !== "ready" || !a.data || !meId) return null;
  return channelPerms(a.data, meId, hit.channel.overwrites, effectiveUserOverwrites(platform, a.data, hit.channel, meId));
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
  const r = checkPerms(a.data, meId, cur.channel.overwrites, effectiveUserOverwrites(platform, a.data, cur.channel, meId));
  return { ...r, channelId, guildId: cur.guildId, name: cur.channel.name };
}

export function visible(c: Channel): boolean {
  const p = permsOf(c.id);
  if (channelPlatform(c.id) === "oopz") return p !== null;
  return p !== null && has(p, Perm.VIEW);
}

export function readable(channelId: string): boolean {
  const hit = channelById(channelId);
  if (!hit) return false;
  const p = permsOf(channelId);
  return p !== null && has(p, Perm.VIEW);
}

export function denied(channelId: string): boolean {
  const p = permsOf(channelId);
  return p !== null && !has(p, Perm.VIEW);
}

function purgeHidden() {
  for (const g of session.guilds) {
    if (session.access[g.id]?.status !== "ready") continue;
    for (const grp of g.groups)
      for (const c of grp.channels) {
        if (visible(c)) continue;
        if (session.messages[c.id]) setSession("messages", c.id, undefined!);
        if (session.history[c.id]) setSession("history", c.id, undefined!);
        if (session.unread[c.id]) setSession("unread", c.id, undefined!);
      }
  }
}

export function accessState(guildId: string): "loading" | "failed" | "ready" {
  return session.access[guildId]?.status ?? "loading";
}

export function voiceBlock(channelId: string): null | "loading" | "failed" | "denied" {
  const hit = channelById(channelId);
  if (!hit) return "denied";
  const st = session.access[hit.guildId]?.status;
  if (st === "failed") return "failed";
  const p = permsOf(channelId);
  if (p === null) return st === "ready" ? "denied" : "loading";
  return has(p, Perm.VIEW | Perm.VOICE_CONNECT) ? null : "denied";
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
  const p = permsOf(t.channelId);
  if (p === null) return st === "ready" ? "none" : "loading";
  if (!has(p, Perm.VIEW | Perm.SEND)) return "denied";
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
