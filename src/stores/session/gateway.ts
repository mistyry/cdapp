import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { api, MsgType, type Platform, type Raw } from "../../lib/api";
import type { Message } from "../types";
import { isText, parseCards, toAttachment, Kind } from "../../lib/content";
import { voice, voiceActive, voiceNetworkBack, voicePlatform } from "../voice";
import { Effect, playEffect } from "../effects";
import { ui, currentChannelId, currentChatCode } from "../ui";
import { enterVoice, isUnjoinedKookVoice, loadAccess } from "./access";
import { expire, expireOopz } from "./auth";
import { parse, plainContent, remember, rememberRefs, stamp, toLive, toQuote, toUser, voiceUsers } from "./convert";
import { dmPlatform, loadDms, noteDmRead, onPrivate, refreshDm } from "./dm";
import { applyReaction, onUpdated, removeMessage } from "./edit";
import { applyRemoteKookFolders } from "./folders";
import { append, refreshLatest } from "./history";
import { dropSubscription, ensureMembers, invalidateMembers, onUserList, patchMember } from "./members";
import { activate, activated, refreshGuild, reloadChannels, visited } from "./nav";
import { channelById, channelPlatform, dmKey, dualLoggedIn, guildOf, guildOfAny, guildPlatform, isDmKey, platformMeId, report, scopedPlatform, session, setSession, st, type GatewayInfo, type GatewayPhase } from "./state";
import { noteRead, noteUnread, syncUnread, windowActive } from "./unread";

let unlisten: UnlistenFn[] = [];
let listenerGen = 0;
let listenersReady = false;
let listenerInit: Promise<void> | null = null;

export function stopListeners() {
  listenerGen++;
  listenerInit = null;
  listenersReady = false;
  unlisten.forEach((f) => f());
  unlisten = [];
  activated.clear();
  visited.clear();
}

const syncGen: Record<Platform, number> = { kook: 0, oopz: 0 };
const syncPending: Record<Platform, boolean> = { kook: false, oopz: false };

const GATEWAY_ORDER: Record<GatewayPhase, number> = {
  reconnecting: 4,
  syncing: 3,
  online: 2,
  connecting: 1,
  offline: 0,
};

export function syncAggregatedGateway(prefer?: Platform) {
  const active: Platform[] = [];
  for (const p of ["kook", "oopz"] as const) {
    if (platformMeId(p) || session.gateways[p].status !== "offline") active.push(p);
  }
  if (!active.length) {
    setSession({ gateway: "offline", gatewayInfo: null });
    return;
  }
  let best: Platform = active[0];
  for (const p of active) {
    const diff = GATEWAY_ORDER[session.gateways[p].status] - GATEWAY_ORDER[session.gateways[best].status];
    if (diff > 0 || (diff === 0 && p === prefer)) best = p;
  }
  const picked = session.gateways[best];
  setSession({ gateway: picked.status, gatewayInfo: picked.status === "reconnecting" ? picked.info : null });
}

function setGatewayState(platform: Platform, status: GatewayPhase, info: GatewayInfo) {
  setSession("gateways", platform, { status, info });
  syncAggregatedGateway(platform);
}

export function resetPlatformGateway(platform: Platform) {
  syncGen[platform]++;
  syncPending[platform] = false;
  if (platform === "kook") activated.clear();
  for (const id of visited) if (guildPlatform(id) === platform) visited.delete(id);
  setSession("gateways", platform, { status: "offline", info: null });
  syncAggregatedGateway();
}

export async function resync(quiet = false, platform?: Platform) {
  const targets: Platform[] = platform
    ? [platform]
    : dualLoggedIn()
      ? ["kook", "oopz"]
      : [session.oopz && !session.me ? "oopz" : "kook"];
  const matches = (p: Platform) => targets.includes(p);
  const my: Partial<Record<Platform, number>> = {};
  const gens = { kook: st.account, oopz: st.oopzAccount };
  for (const p of targets) {
    my[p] = ++syncGen[p];
    syncPending[p] = true;
    if (p === "kook") activated.clear();
    setGatewayState(p, "syncing", null);
  }
  const same = () =>
    targets.every((p) => my[p] === syncGen[p] && (p === "oopz" ? gens.oopz === st.oopzAccount : gens.kook === st.account));
  const activations = matches("kook")
    ? Promise.all([...visited].filter((id) => guildPlatform(id) === "kook").map((id) => activate(id)))
    : Promise.resolve([] as boolean[]);
  const accesses = Promise.all([...visited].filter((id) => matches(guildPlatform(id))).map((id) => loadAccess(id, true)));
  for (const g of session.guilds) if (g.loaded && matches(g.platform ?? "kook")) void reloadChannels(g.id);
  if (matches("kook")) dropSubscription();
  if (ui.showMembers && ui.target.kind === "channel" && matches(guildPlatform(ui.target.guildId))) void ensureMembers(true);
  const cur = currentChannelId();
  const dmCodes = Object.keys(session.messages).filter(isDmKey).map((k) => k.slice(3)).filter((code) => matches(dmPlatform(code)));
  const ids = Object.keys(session.messages)
    .filter((k) => !isDmKey(k) && matches(channelPlatform(k)) && !isUnjoinedKookVoice(k))
    .sort((a, b) => Number(b === cur) - Number(a === cur));
  let failed = 0;
  for (const id of ids) {
    if (!same()) return;
    if (!(await refreshLatest(id))) failed++;
  }
  if (session.dmList.loaded && !(await loadDms(false, targets.length === 1 ? targets[0] : undefined))) failed++;
  for (const code of dmCodes) {
    if (!same()) return;
    if (!(await refreshDm(code))) failed++;
  }
  failed += (await activations).filter((ok) => !ok).length;
  failed += (await accesses).filter((ok) => !ok).length;
  if (!same()) return;
  if (!(await syncUnread(targets.length === 1 ? targets[0] : undefined))) failed++;
  if (!same()) return;
  for (const p of targets) syncPending[p] = false;
  if (failed) diag(`补偿完成，${failed} 项失败`, "warn");
  for (const p of targets) setGatewayState(p, "online", null);
  setSession("recovery", quiet && !failed ? null : failed ? "partial" : "rebuilt");
}

export function reconnectNow() {
  const targets = (["kook", "oopz"] as const).filter((p) => session.gateways[p].status === "reconnecting");
  if (targets.length) {
    for (const p of targets) api.gatewayReconnect(scopedPlatform(p)).catch(report);
    return;
  }
  if (session.gateway === "reconnecting") api.gatewayReconnect().catch(report);
}

export function networkBack() {
  reconnectNow();
  voiceNetworkBack();
}

export type GatewayStatus =
  | { state: "ready"; platform?: Platform; kind: "new" | "resumed" | "rebuilt" }
  | { state: "disconnected"; platform?: Platform; reason: string; retry_in_ms: number };

export type SessionExpiredPayload = string | { platform?: Platform; message: string };

export const diag = (message: string, level: "info" | "warn" | "debug" = "info") => void api.clientLog(level, message).catch(() => {});

export function onGatewayStatus(st: GatewayStatus) {
  if (st.platform && (session.me || session.oopz) && !platformMeId(st.platform)) return;
  const platform: Platform = st.platform ?? (!session.me && session.oopz ? "oopz" : "kook");
  diag(st.state === "disconnected" ? `网关状态 disconnected，${st.retry_in_ms}ms 后重连` : `网关状态 ready ${st.kind}`);
  if (st.state === "disconnected") {
    syncGen[platform]++;
    setGatewayState(platform, "reconnecting", { reason: st.reason, retryAt: Date.now() + st.retry_in_ms });
    setSession("recovery", null);
    return;
  }
  if (st.kind !== "new" && (!st.platform || st.platform === voicePlatform())) voiceNetworkBack();
  if (st.kind === "resumed" && !syncPending[platform]) {
    setGatewayState(platform, "online", null);
    setSession("recovery", "resumed");
    return;
  }
  setGatewayState(platform, "syncing", null);
  void resync(st.kind === "new", platform);
}

function handleSessionExpired(payload: SessionExpiredPayload) {
  const kookGen = st.account;
  const oopzGen = st.oopzAccount;
  const hasKook = Boolean(session.me);
  const hasOopz = Boolean(session.oopz);
  if (!hasKook && !hasOopz) return;
  if (typeof payload === "object" && payload !== null) {
    const msg = payload.message ?? "";
    if (payload.platform === "oopz") {
      if (hasOopz) expireOopz(msg, oopzGen);
      return;
    }
    if (payload.platform === "kook") {
      if (hasKook) expire(msg, kookGen);
      return;
    }
    if (hasKook && !hasOopz) expire(msg, kookGen);
    else if (!hasKook && hasOopz) expireOopz(msg, oopzGen);
    return;
  }
  if (hasKook && !hasOopz) expire(payload, kookGen);
  else if (!hasKook && hasOopz) expireOopz(payload, oopzGen);
}

async function ensureListeners() {
  if (listenersReady && unlisten.length) return;
  if (listenerInit) return listenerInit;
  const my = ++listenerGen;
  const task = Promise.all([
    listen<GatewayStatus>("gateway://status", ({ payload }) => onGatewayStatus(payload)),
    listen<SessionExpiredPayload>("session://expired", ({ payload }) => handleSessionExpired(payload)),
    listen<Raw>("gateway://event", ({ payload }) => onEvent(payload)),
  ]).then((fns) => {
    if (my !== listenerGen) {
      fns.forEach((f) => f());
      return;
    }
    unlisten.forEach((f) => f());
    unlisten = fns;
    listenersReady = true;
  }).finally(() => {
    if (listenerInit === task) listenerInit = null;
  });
  listenerInit = task;
  return task;
}

export async function startGateway(gen: number, platform: Platform = "kook") {
  if (platform === "kook") {
    activated.clear();
    for (const id of visited) if (guildPlatform(id) === "kook") visited.delete(id);
  }
  setGatewayState(platform, "connecting", null);
  await ensureListeners();
  const stillMine = platform === "oopz" ? gen === st.oopzAccount : gen === st.account;
  if (!stillMine || !listenersReady || !unlisten.length) return;
  await api.gatewayStart(platform === "oopz" || dualLoggedIn() ? platform : undefined);
}

export const seenMsgs = new Set<string>();
export const SEEN_LIMIT = 2000;
export function firstSeen(id: string): boolean {
  if (!id || seenMsgs.has(id)) return false;
  seenMsgs.add(id);
  if (seenMsgs.size > SEEN_LIMIT) seenMsgs.delete(seenMsgs.values().next().value!);
  return true;
}

export function onEvent(d: Raw) {
  const hint: Platform | undefined = d.platform === "oopz" ? "oopz" : d.platform === "kook" ? "kook" : undefined;
  if (d.type === "SYS_MSG") return onSystem(parse(d.content), String(d.toUserId ?? d.target_id ?? ""), hint);
  if (d.channelType === "PERSON" || d.type === "PRIVATE_MSG") return onPrivate(d);
  if (d.channelType === "GROUP" || d.type === "CHANNEL_MSG" || d.channel_type === "GROUP") {
    if (!firstSeen(String(d.msgId ?? ""))) return;
    const content = parse(d.content);
    const extra: Raw = parse(d.extra ?? content?.extra) ?? {};
    const channelId = String(d.toUserId ?? d.target_id);
    const platform = hint ?? channelPlatform(channelId);
    const author = toUser(extra.author ?? { id: d.fromUserId });
    remember(author);
    const createAt = Number(d.msgTimestamp ?? Date.now());
    const guildId = String(extra.guild_id ?? "") || guildOf(channelId)?.id || guildOfAny(channelId)?.id || "";
    const rawTimestamp = extra.raw_timestamp ? String(extra.raw_timestamp) : undefined;
    const msg: Message = {
      id: String(d.msgId), author: author.id, createAt, ...stamp(createAt),
      type: Number(extra.type ?? content?.type ?? MsgType.TEXT),
      content: String(content?.content ?? (typeof d.content === "string" ? d.content : "")),
      quote: toQuote(extra.quote),
      name: author.name, avatar: author.avatar, system: Boolean(extra.author?.is_sys) || undefined,
      ...(platform === "oopz" ? { platform } : {}),
      ...(guildId && platform === "oopz" ? { guildId } : {}),
      ...(rawTimestamp ? { rawTimestamp } : {}),
    };
    rememberRefs(extra.kmarkdown);
    if (typeof extra.last_msg_content === "string") setPreview(channelId, extra.last_msg_content);
    if (msg.type === Kind.FILE && parseCards(msg.content)?.length) msg.type = Kind.CARD;
    if (!isText(msg.type) && msg.type !== Kind.IMAGE) msg.attachment = toAttachment(extra.attachments);
    append(channelId, msg);
    if (author.id === platformMeId(platform)) return;
    noteUnread(channelId, guildId, createAt, 0);
  }
}

export function setPreview(channelId: string, text: string) {
  for (const [gi, g] of session.guilds.entries()) {
    for (const [i, grp] of g.groups.entries()) {
      const j = grp.channels.findIndex((c) => c.id === channelId);
      if (j >= 0) return void setSession("guilds", gi, "groups", i, "channels", j, "preview", text || undefined);
    }
  }
}

export function onVoicePresence(body: Raw, joined: boolean) {
  const uid = String(body.id ?? "");
  const cid = String(body.channel?.id ?? "");
  const gid = String(body.channel?.guild_id ?? "") || guildOfAny(cid)?.id || "";
  const gi = session.guilds.findIndex((g) => g.id === gid);
  if (!uid || !cid || gi < 0) return;
  const [user] = voiceUsers([body]);
  session.guilds[gi].groups.forEach((g, i) => g.channels.forEach((ch, j) => {
    if (ch.type !== "voice") return;
    const list = ch.users ?? [];
    const has = list.some((x) => x.id === uid);
    const want = joined && ch.id === cid;
    if (has && want) return void setSession("guilds", gi, "groups", i, "channels", j, "users", list.map((x) => (x.id === uid ? user : x)));
    if (has === want) return;
    setSession("guilds", gi, "groups", i, "channels", j, "users", want ? [...list, user] : list.filter((x) => x.id !== uid));
  }));
}

export function onLiveStatus(body: Raw) {
  const uid = String(body.user?.id ?? "");
  const cid = String(body.channel?.id ?? "");
  if (!uid || !cid) return;
  const live = toLive(body.user?.live_info);
  session.guilds.forEach((g, gi) => g.groups.forEach((grp, i) => grp.channels.forEach((ch, j) => {
    if (ch.id !== cid || ch.type !== "voice") return;
    const list = ch.users ?? [];
    if (!list.some((x) => x.id === uid)) return;
    setSession("guilds", gi, "groups", i, "channels", j, "users", list.map((x) => {
      if (x.id !== uid) return x;
      const { live: _, ...rest } = x;
      return live ? { ...rest, live } : rest;
    }));
  })));
}

export function liveOf(channelId: string, userId: string) {
  return channelById(channelId)?.channel.users?.find((x) => x.id === userId)?.live;
}

function canFollowVoiceMove(to: string, from: string, platformHint?: Platform): boolean {
  if (!to || voice.channelId === to) return false;
  const current = voicePlatform();
  if (platformHint && current !== platformHint) return false;
  const targetPlatform = guildOfAny(to) ? channelPlatform(to) : (platformHint ?? "kook");
  if (targetPlatform !== current) return false;
  if (from && voice.channelId !== from) return false;
  return voiceActive() || ((platformHint === "oopz" || Boolean(from)) && voice.phase === "disconnected" && voice.reason === "replaced");
}

export function onSystem(c: Raw | null, target = "", platformHint?: Platform) {
  if (!c) return;
  const body = c.body ?? {};
  switch (c.type) {
    case "live_status_changed":
      onLiveStatus(body);
      break;
    case "updated_user_list": {
      const data = body.user_list_data?.data;
      if (Array.isArray(data)) onUserList(String(body.channel_id ?? ""), data);
      break;
    }
    case "move_to_channel": {
      const to = String(body.id ?? "");
      const from = String(body.from ?? "");
      if (canFollowVoiceMove(to, from, platformHint)) void enterVoice(to, null, platformHint);
      break;
    }
    case "joined_channel":
    case "exited_channel":
      onVoicePresence(body, c.type === "joined_channel");
      break;
    case "user_state_change": {
      const uid = String(body.user_id ?? "");
      if (target && uid) patchMember(target, uid, body);
      break;
    }
    case "joined_guild":
    case "exited_guild":
      if (target) invalidateMembers(target);
      break;
    case "user_role_change": {
      const gid = String(body.guild_id ?? target);
      if (!gid) break;
      if (String(body.user_id ?? "") === platformMeId(guildPlatform(gid))) void loadAccess(gid, true);
      invalidateMembers(gid);
      break;
    }
    case "updated_role":
    case "added_role":
    case "deleted_role":
      if (target) {
        void loadAccess(target, true);
        invalidateMembers(target);
      }
      break;
    case "added_channel":
    case "updated_channel":
    case "deleted_channel":
    case "batch_added_channel":
    case "batch_updated_channel":
    case "batch_deleted_channel":
    case "sort_channel": {
      const gid = String(body.guild_id ?? target);
      if (session.guilds.some((g) => g.id === gid && g.loaded)) void reloadChannels(gid);
      break;
    }
    case "message_updated":
    case "updated_message":
      onUpdated(String(body.channel_id ?? ""), String(body.rong_id ?? body.msg_id ?? ""), body);
      break;
    case "deleted_message": {
      const cid = String(body.channel_id ?? "");
      const id = String(body.rong_id ?? body.msg_id ?? "");
      const list = session.messages[cid];
      const latest = list?.[list.length - 1]?.id === id;
      removeMessage(cid, id);
      const gid = String(body.guild_id ?? "") || guildOf(cid)?.id || guildOfAny(cid)?.id || "";
      if (gid && guildPlatform(gid) === "kook" && (latest || !list)) refreshGuild(gid);
      break;
    }
    case "add_reaction":
    case "added_reaction":
    case "delete_reaction":
    case "deleted_reaction": {
      const id = String(body.emoji?.id ?? "");
      const user = String(body.user_id ?? "");
      if (!id || !user) break;
      applyReaction(String(body.channel_id ?? ""), String(body.rong_id ?? body.msg_id ?? ""),
        { id, name: String(body.emoji?.name ?? id) }, user, c.type.startsWith("add"));
      break;
    }
    case "desktop_notification":
      onNotification(body);
      break;
    case "unread_count_changed": {
      const id = String(body.channel_id ?? "");
      if (!id) break;
      const at = Number(body.msg_time ?? body.time ?? 0);
      noteUnread(id, String(body.guild_id ?? ""), at, Math.max(0, Number(body.mention_count ?? 0)));
      break;
    }
    case "mark_as_batchread":
      for (const c of Array.isArray(body.channel) ? body.channel : []) if (c?.channel_id) noteRead(String(c.channel_id), Number(c.time ?? 0));
      for (const c of Array.isArray(body.user_chat) ? body.user_chat : []) noteDmRead(c);
      break;
    case "private_message_updated": {
      const code = String(body.code ?? "");
      const id = String(body.rong_id ?? body.msg_id ?? "");
      if (!code || !id) break;
      onUpdated(dmKey(code), id, body);
      const list = session.messages[dmKey(code)];
      const i = session.dms.findIndex((c) => c.code === code);
      if (i >= 0 && list?.[list.length - 1]?.id === id) setSession("dms", i, "preview", plainContent(Number(body.type ?? Kind.KMARKDOWN), String(body.content ?? "")));
      break;
    }
    case "private_message_deleted": {
      const code = String(body.code ?? "");
      const id = String(body.rong_id ?? body.msg_id ?? "");
      if (code && id) removeMessage(dmKey(code), id);
      if (code && session.dmList.loaded) void loadDms();
      break;
    }
    case "private_add_reaction":
    case "private_delete_reaction": {
      const code = String(body.code ?? "");
      const eid = String(body.emoji?.id ?? "");
      const user = String(body.user_id ?? "");
      const platform = platformHint ?? dmPlatform(code);
      if (!code || !eid || (!user && platform !== "oopz")) break;
      applyReaction(dmKey(code), String(body.rong_id ?? body.msg_id ?? ""), { id: eid, name: String(body.emoji?.name ?? eid) }, user, c.type === "private_add_reaction");
      break;
    }
    case "guild_folders_updated": {
      if (Array.isArray(body.folders)) applyRemoteKookFolders(body.folders);
      break;
    }
    case "updated_guild": {
      const i = session.guilds.findIndex((g) => g.id === body.id);
      if (i >= 0) setSession("guilds", i, { name: body.name, icon: body.icon || undefined, ...(body.live_count != null && { liveCount: Number(body.live_count) || 0 }) });
      const gid = String(body.id ?? "");
      if (i >= 0 && visited.has(gid)) refreshGuild(gid);
      break;
    }
  }
}

export function resetGateway() {
  syncGen.kook++;
  syncGen.oopz++;
  syncPending.kook = false;
  syncPending.oopz = false;
  seenMsgs.clear();
}

const notified = new Set<string>();
export function onNotification(body: Raw) {
  const extra: Raw = body.extra ?? {};
  const id = String(extra.msg_id ?? "");
  if (id) {
    if (notified.has(id)) return;
    notified.add(id);
    if (notified.size > 500) notified.delete(notified.values().next().value!);
  }
  if (extra.gift_triggered) return;
  const author = String(extra.author_id ?? extra.chat_user_id ?? "");
  if (author && (author === session.me?.id || author === session.oopz?.uid)) return;
  const channelId = String(extra.channel_id ?? "");
  const viewing = windowActive() && !ui.settings && (
    (channelId && channelId !== "0" && channelId === currentChannelId()) ||
    (!channelId && !!extra.chat_user_id && session.dms.some((c) => c.code === currentChatCode() && c.target.id === String(extra.chat_user_id)))
  );
  if (viewing) return;
  playEffect(extra.mention ? Effect.MENTION : Effect.MESSAGE);
}

export function dropSelfFromVoice(channelId: string) {
  const uid = platformMeId(channelPlatform(channelId));
  if (uid && channelId) onVoicePresence({ id: uid, channel: { id: channelId } }, false);
}
