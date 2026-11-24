import { api, errorText, type Platform } from "../lib/api";
import { has, Perm } from "../lib/perms";
import type { Channel } from "./types";
import { permsOf } from "./session";
import { channelById, channelPlatform, guildOfAny, platformMeId, scopedPlatform, session } from "./session/state";
import { setVoice, voice, voicePlatform } from "./voice";

export type ModPerms = { voiceManage: boolean; mute: boolean; deafen: boolean; kick: boolean; ban: boolean };

export function modPerms(channelId: string): ModPerms {
  const p = permsOf(channelId);
  const ok = (bit: number) => p !== null && has(p, bit);
  const isOopz = channelPlatform(channelId) === "oopz";
  return {
    voiceManage: ok(Perm.VOICE_MANAGE),
    mute: ok(Perm.SERVER_MUTE),
    deafen: !isOopz && ok(Perm.SERVER_DEAFEN),
    kick: !isOopz && ok(Perm.KICK),
    ban: !isOopz && ok(Perm.BAN),
  };
}

export const anyMod = (m: ModPerms) => m.voiceManage || m.mute || m.deafen || m.kick || m.ban;

export function moveTargets(channelId: string): Channel[] {
  const g = guildOfAny(channelId);
  if (!g) return [];
  const out: Channel[] = [];
  for (const grp of g.groups)
    for (const c of grp.channels) {
      if (c.type !== "voice" || c.id === channelId) continue;
      const p = permsOf(c.id);
      if (p !== null && has(p, Perm.VIEW)) out.push(c);
    }
  return out;
}

const guildIdOf = (channelId: string) => channelById(channelId)?.guildId ?? "";

function currentUserVoiceChannel(guildId: string, userId: string): string | undefined {
  const g = session.guilds.find((x) => x.id === guildId);
  if (g) {
    for (const grp of g.groups) {
      for (const c of grp.channels) {
        if (c.type === "voice" && c.users?.some((u) => u.id === userId)) return c.id;
      }
    }
  }
  return voice.channelId || undefined;
}

function patchPeer(id: string, patch: { serverMute?: boolean; serverDeafen?: boolean }) {
  const i = voice.peers.findIndex((p) => p.id === id);
  if (i >= 0) setVoice("peers", i, patch);
}

async function run(f: () => Promise<void>): Promise<string | null> {
  try {
    await f();
    return null;
  } catch (e) {
    return errorText(e);
  }
}

export async function setServerMute(channelId: string, userId: string, kind: "mute" | "deafen", on: boolean) {
  const p = scopedPlatform(channelPlatform(channelId));
  const err = await run(() => api.guildMute(guildIdOf(channelId), userId, kind, on, p));
  if (!err) patchPeer(userId, kind === "mute" ? { serverMute: on } : { serverDeafen: on });
  return err;
}

export const kickFromVoice = (channelId: string, userId: string) => {
  const p = scopedPlatform(channelPlatform(channelId));
  return run(() => api.voiceKick(channelId, userId, p ? { guildId: guildIdOf(channelId), platform: p } : undefined));
};

export const moveToVoice = (targetId: string, userId: string, fromChannelId?: string) => {
  const p = scopedPlatform(channelPlatform(targetId));
  const guildId = guildIdOf(targetId);
  const from = fromChannelId ?? currentUserVoiceChannel(guildId, userId);
  return run(() => api.voiceMove(targetId, userId, p ? { fromChannelId: from, guildId, platform: p } : undefined));
};

export const kickFromGuild = (channelId: string, userId: string) =>
  run(() => api.guildKick(guildIdOf(channelId), userId, scopedPlatform(channelPlatform(channelId))));

export const banFromGuild = (channelId: string, userId: string) =>
  run(() => api.guildBan(guildIdOf(channelId), userId, scopedPlatform(channelPlatform(channelId))));

export const isMe = (id: string, platform?: Platform) => id === platformMeId(platform ?? voicePlatform());
