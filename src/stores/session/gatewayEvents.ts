import type { Platform, Raw } from "../../lib/api";
import { Kind } from "../../lib/content";
import { voice, voiceActive, voicePlatform } from "../voice";
import { Effect, playEffect } from "../effects";
import { ui, currentChannelId, currentChatCode } from "../ui";
import { enterVoice, loadAccess } from "./access";
import { parseMsgType, plainContent, toLive, voiceUsers } from "./convert";
import { dmPlatform, loadDms, noteDmRead } from "./dm";
import { applyReaction, onUpdated, removeMessage } from "./edit";
import { applyRemoteKookFolders } from "./folders";
import { invalidateMembers, onUserList, patchMember, refreshMembers } from "./members";
import { refreshGuild, reloadChannels, visited } from "./nav";
import { channelById, channelPlatform, dmKey, guildOf, guildOfAny, guildPlatform, platformMeId, session, setSession } from "./state";
import { noteRead, noteUnread, windowActive } from "./unread";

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

export function onSystem(c: Raw | null, target = "", platformHint?: Platform) {
  if (!c) return;
  const body = c.body ?? {};
  switch (c.type) {
    case "live_status_changed":
      onLiveStatus(body);
      break;
    case "updated_user_list": {
      const cid = String(body.channel_id ?? "");
      if (body.is_refresh) {
        if (session.members?.channelId === cid) void refreshMembers(true);
        break;
      }
      const data = body.user_list_data?.data;
      if (Array.isArray(data)) onUserList(cid, data, body.user_list_data);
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
    case "oopz_group_create":
    case "oopz_group_change":
    case "oopz_group_delete":
    case "oopz_group_drag":
    case "oopz_channel_drag":
    case "oopz_channel_delete": {
      const area = String(body.area || target || "");
      if (area && session.guilds.some((g) => g.id === area && g.loaded)) void reloadChannels(area);
      break;
    }
    case "oopz_channel_create": {
      const area = String(body.area || target || "");
      if (!area) break;
      const loaded = session.guilds.some((g) => g.id === area && g.loaded);
      if (loaded) void reloadChannels(area);
      if (Boolean(body.secret || body.accessControlEnabled) && (loaded || Boolean(session.access[area]))) {
        void loadAccess(area, true);
      }
      break;
    }
    case "oopz_channel_setting_changed": {
      const area = String(body.area || target || "");
      if (!area) break;
      const loaded = session.guilds.some((g) => g.id === area && g.loaded);
      if (loaded) void reloadChannels(area);
      if (loaded || Boolean(session.access[area])) void loadAccess(area, true);
      break;
    }
    case "oopz_role_changed":
    case "oopz_role_order_changed":
    case "oopz_privilege_changed": {
      const area = String(body.area || target || "");
      if (area && session.guilds.some((g) => g.id === area)) {
        void loadAccess(area, true);
        invalidateMembers(area);
      }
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
      const last = list?.[list.length - 1];
      if (i >= 0 && last?.id === id) {
        const plat = platformHint ?? dmPlatform(code);
        setSession(
          "dms",
          i,
          "preview",
          plainContent(parseMsgType(body.type, last.type, Kind.KMARKDOWN), String(body.content ?? ""), last.attachment, last.item, {
            sticker: Boolean(body.sticker ?? last.sticker),
            oopz: plat === "oopz",
          }),
        );
      }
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
