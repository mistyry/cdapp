import { createMemo, createRoot } from "solid-js";
import { isServer } from "solid-js/web";
import { createStore } from "solid-js/store";
import { errorText, type DmChatDto, type OopzProfile, type Platform } from "../../lib/api";
import type { FolderDto } from "../../lib/guildFolders";
import type { Access, Channel, DmList, Focus, Group, Guild, History, MemberList, Message, Outgoing, Unread, User } from "../types";

export type GatewayPhase = "offline" | "connecting" | "online" | "reconnecting" | "syncing";
export type GatewayInfo = { reason: string; retryAt: number } | null;
export type GatewayPlatformState = { status: GatewayPhase; info: GatewayInfo };

export const emptyGateways = (): Record<Platform, GatewayPlatformState> => ({
  kook: { status: "offline", info: null },
  oopz: { status: "offline", info: null },
});

export type State = {
  phase: "boot" | "restore_failed" | "login" | "ready";
  notice: string | null;
  oopzNotice: string | null;
  loginTarget: "kook" | "oopz" | null;
  loadFailed: boolean;
  oopzLoadFailed: boolean;
  me: User | null;
  oopz: OopzProfile | null;
  users: Record<string, User>;
  guilds: Guild[];
  folders: FolderDto[] | null;
  oopzFolders: FolderDto[] | null;
  foldersFailed: boolean;
  railOrder: string[];
  openFolders: Record<Platform, string[]>;
  messages: Record<string, Message[]>;
  history: Record<string, History>;
  outbox: Record<string, Outgoing[]>;
  unread: Record<string, Unread>;
  access: Record<string, Access>;
  members: MemberList | null;
  gateway: GatewayPhase;
  gatewayInfo: GatewayInfo;
  gateways: Record<Platform, GatewayPlatformState>;
  recovery: "resumed" | "rebuilt" | "partial" | null;
  error: string | null;
  refs: { roles: Record<string, string>; channels: Record<string, string> };
  focus: Focus | null;
  dms: DmChatDto[];
  dmList: DmList;
  dmByUser: Record<string, string>;
};

export const DM_LIST0: DmList = { loaded: false, loading: false, failed: false, page: 0, pageTotal: 1 };

export const [session, setSession] = createStore<State>({
  phase: "boot", notice: null, oopzNotice: null, loginTarget: null, loadFailed: false, oopzLoadFailed: false, me: null, oopz: null, users: {}, guilds: [], folders: null, oopzFolders: null, foldersFailed: false, railOrder: [], openFolders: { kook: [], oopz: [] }, messages: {}, history: {}, outbox: {}, unread: {}, access: {}, members: null, gateway: "offline", gatewayInfo: null, gateways: emptyGateways(), recovery: null, error: null, refs: { roles: {}, channels: {} }, focus: null, dms: [], dmList: { ...DM_LIST0 }, dmByUser: {},
});

export const report = (e: unknown) => setSession("error", errorText(e));

export const st = { account: 0, oopzAccount: 0, oopzLoadedUid: "", epoch: 0 };
export const accountGen = () => st.account;
export const platformGen = (p: Platform) => (p === "oopz" ? st.oopzAccount : st.account);

export type ChannelEntry = { guildId: string; guild: Guild; channel: Channel };
export type CategoryEntry = { guildId: string; guild: Guild; group: Group };

function buildGuildMap(): Map<string, Guild> {
  const m = new Map<string, Guild>();
  for (const g of session.guilds) {
    if (!m.has(g.id)) m.set(g.id, g);
  }
  return m;
}

function buildChannelMap(): Map<string, ChannelEntry> {
  const m = new Map<string, ChannelEntry>();
  for (const g of session.guilds) {
    for (const grp of g.groups) {
      for (const c of grp.channels) {
        if (!m.has(c.id)) m.set(c.id, { guildId: g.id, guild: g, channel: c });
      }
    }
  }
  return m;
}

function buildCategoryMap(): Map<string, CategoryEntry> {
  const m = new Map<string, CategoryEntry>();
  for (const g of session.guilds) {
    for (const grp of g.groups) {
      if (!grp.loose && !m.has(grp.id)) m.set(grp.id, { guildId: g.id, guild: g, group: grp });
    }
  }
  return m;
}

const guildMap = isServer ? buildGuildMap : createRoot(() => createMemo(buildGuildMap));
const channelMap = isServer ? buildChannelMap : createRoot(() => createMemo(buildChannelMap));
const categoryMap = isServer ? buildCategoryMap : createRoot(() => createMemo(buildCategoryMap));

export function guildById(guildId: string): Guild | undefined {
  return guildMap().get(guildId);
}

export function groupById(guildId: string, groupId: string): Group | undefined {
  return guildById(guildId)?.groups.find((grp) => grp.id === groupId);
}

export function categoryById(categoryId: string): { guildId: string; group: Group } | undefined {
  const hit = categoryMap().get(categoryId);
  return hit ? { guildId: hit.guildId, group: hit.group } : undefined;
}

export const guildPlatform = (guildId: string): Platform => guildById(guildId)?.platform ?? "kook";
export const channelPlatform = (channelId: string): Platform => guildOfAny(channelId)?.platform ?? "kook";
export const dualLoggedIn = () => Boolean(session.me && session.oopz);
export const scopedPlatform = (p: Platform): Platform | undefined => (p === "oopz" || dualLoggedIn() ? p : undefined);
export const platformMeId = (p: Platform): string | undefined => (p === "oopz" ? session.oopz?.uid : session.me?.id);
export const platformMeUser = (p: Platform): User | undefined => {
  if (p === "kook") return session.me ?? undefined;
  if (!session.oopz) return undefined;
  return {
    id: session.oopz.uid,
    name: session.oopz.name || session.oopz.uid,
    tag: session.oopz.pid || undefined,
    avatar: session.oopz.avatar || undefined,
    online: true,
    pid: session.oopz.pid || undefined,
  };
};
export const isChatChannel = (_g: Guild, c: Channel) => c.type === "text" || c.type === "voice";

export const sessionUp = (p?: Platform) => {
  if (p) {
    const s = session.gateways[p].status;
    if (s !== "offline") return s === "online" || s === "syncing";
    const other: Platform = p === "kook" ? "oopz" : "kook";
    if (session.gateways[other].status !== "offline") return false;
  }
  return session.gateway === "online" || session.gateway === "syncing";
};

export function guildOf(channelId: string) {
  const hit = channelMap().get(channelId);
  return hit && isChatChannel(hit.guild, hit.channel) ? hit.guild : undefined;
}

export function channelById(channelId: string): { guildId: string; channel: Channel } | undefined {
  const hit = channelMap().get(channelId);
  return hit ? { guildId: hit.guildId, channel: hit.channel } : undefined;
}

export function guildOfAny(channelId: string) {
  return channelMap().get(channelId)?.guild;
}

export const dmKey = (code: string) => `dm:${code}`;
export const isDmKey = (k: string) => k.startsWith("dm:");
export const dmUserKey = (userId: string, platform: Platform = "kook") => (platform === "oopz" ? `oopz:${userId}` : userId);
