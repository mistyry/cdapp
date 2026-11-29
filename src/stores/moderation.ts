import { api, errorText, type Platform } from "../lib/api";
import type { Channel } from "./types";
import { channelCapsIn, guildCapsOf } from "./session/access";
import { channelById, channelPlatform, guildOfAny, guildPlatform, platformMeId, scopedPlatform, session } from "./session/state";
import { setVoice, voice, voicePlatform } from "./voice";

export type ModPerms = { voiceManage: boolean; mute: boolean; deafen: boolean; kick: boolean; ban: boolean };

const NO_MOD: ModPerms = { voiceManage: false, mute: false, deafen: false, kick: false, ban: false };

export function modPerms(channelId: string): ModPerms {
  const hit = channelById(channelId);
  if (!hit) return { ...NO_MOD };
  const platform = guildPlatform(hit.guildId);
  const gcaps = guildCapsOf(hit.guildId);
  const ccaps = channelCapsIn(hit.guildId, platform, hit.channel);
  if (!gcaps || !ccaps) return { ...NO_MOD };
  const isOopz = platform === "oopz";
  return {
    voiceManage: ccaps.canVoiceManage,
    mute: ccaps.canServerMute,
    deafen: !isOopz && ccaps.canServerDeafen,
    kick: !isOopz && gcaps.kickMembers,
    ban: !isOopz && gcaps.banMembers,
  };
}

export const anyMod = (m: ModPerms) => m.voiceManage || m.mute || m.deafen || m.kick || m.ban;

export function moveTargets(channelId: string): Channel[] {
  const g = guildOfAny(channelId);
  if (!g) return [];
  const platform = g.platform ?? "kook";
  const out: Channel[] = [];
  for (const grp of g.groups)
    for (const c of grp.channels) {
      if (c.type !== "voice" || c.id === channelId) continue;
      if (channelCapsIn(g.id, platform, c)?.canView) out.push(c);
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
