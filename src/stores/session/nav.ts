import { batch } from "solid-js";
import { reconcile } from "solid-js/store";
import { api, errorKind, type Platform, type Raw } from "../../lib/api";
import { parseFolders, type FolderDto } from "../../lib/guildFolders";
import type { Channel, Guild } from "../types";
import { closeViewer, pauseActiveAudio } from "../mediaViewer";
import { closeUserCard } from "../userCard";
import { ui, setUi, NONE, DM_VIEW } from "../ui";
import { canOpenChat, leaveHidden, loadAccess, readableIn, refreshAccess } from "./access";
import { toGroups } from "./convert";
import { loadDms } from "./dm";
import { loadHistory } from "./history";
import { channelById, guildById, guildPlatform, isChatChannel, platformGen, platformMeId, report, scopedPlatform, session, sessionUp, setSession, st } from "./state";
import { loadUnread, readCurrent } from "./unread";

export function syncActivePlatform(platform: Platform) {
  if (!platformMeId(platform)) return;
  void api.setActivePlatform(platform).catch(() => {});
}

function buildOopzFolders(list: Raw[]): FolderDto[] | null {
  const out: FolderDto[] = [];
  const byId = new Map<string, FolderDto>();
  let hasFolders = false;
  for (const g of list) {
    const id = String(g.id ?? "");
    if (!id) continue;
    const fid = typeof g.folder_id === "string" ? g.folder_id : "";
    const fname = typeof g.folder_name === "string" ? g.folder_name : "";
    if (!fid) {
      out.push({ id: "", name: "", color: null, guildIds: [id] });
      continue;
    }
    hasFolders = true;
    const existing = byId.get(fid);
    if (existing) existing.guildIds.push(id);
    else {
      const f: FolderDto = { id: fid, name: fname, color: null, guildIds: [id] };
      byId.set(fid, f);
      out.push(f);
    }
  }
  return hasFolders ? out : null;
}

let folderSeq = 0;
export async function loadFolders() {
  const gen = st.account;
  const seq = ++folderSeq;
  const mine = () => gen === st.account && seq === folderSeq;
  setSession("foldersFailed", false);
  try {
    const folders = parseFolders(await api.guildFolders(scopedPlatform("kook")));
    if (mine()) setSession("folders", folders);
  } catch {
    if (mine()) setSession("foldersFailed", true);
  }
}

export async function loadGuilds() {
  const gen = st.account;
  setSession("loadFailed", false);
  void loadFolders();
  try {
    const list = await api.guilds(scopedPlatform("kook"));
    if (gen !== st.account) return;
    const kook = list.map((g) => ({
      id: String(g.id), name: g.name, icon: g.icon || undefined, platform: "kook" as const,
      groups: [], liveCount: Number(g.live_count) || 0,
    }));
    const oopz = session.guilds.filter((g) => g.platform === "oopz");
    setSession("guilds", [...kook, ...oopz]);
  } catch (e) {
    if (gen !== st.account) return;
    setSession("loadFailed", true);
    report(e);
    return;
  }
  const first = session.guilds.find((g) => (g.platform ?? "kook") === "kook");
  if (first && !ui.view) await selectGuild(first.id);
}

export async function loadOopzGuilds() {
  const gen = st.oopzAccount;
  const uid = session.oopz?.uid ?? "";
  if (!uid) return;
  setSession("oopzLoadFailed", false);
  try {
    const list = await api.guilds("oopz");
    if (gen !== st.oopzAccount || session.oopz?.uid !== uid) return;
    const oopz = list.map((g) => ({
      id: String(g.id), name: g.name, icon: g.icon || undefined, platform: "oopz" as const,
      groups: [], liveCount: 0,
    }));
    const kook = session.guilds.filter((g) => (g.platform ?? "kook") === "kook");
    setSession({ guilds: [...kook, ...oopz], oopzFolders: buildOopzFolders(list) });
    st.oopzLoadedUid = uid;
    void loadUnread("oopz");
  } catch (e) {
    if (gen !== st.oopzAccount) return;
    setSession("oopzLoadFailed", true);
    report(e);
    return;
  }
  const first = session.guilds.find((g) => g.platform === "oopz");
  if (first && !ui.view) await selectGuild(first.id);
}

export const activated = new Set<string>();

export function openDm() {
  st.epoch++;
  closeUserCard();
  closeViewer();
  pauseActiveAudio();
  setUi({ view: DM_VIEW, target: NONE });
  if (!session.dmList.loaded && !session.dmList.loading) void loadDms();
}

function pickChannel(guild: Guild, platform: Platform): Channel | undefined {
  let firstChat: Channel | undefined;
  let firstText: Channel | undefined;
  let lastHit: Channel | undefined;
  let defHit: Channel | undefined;
  const lastId = ui.lastChannel[guild.id];
  const defId = session.access[guild.id]?.data?.defaultChannelId;
  for (const grp of guild.groups) {
    for (const c of grp.channels) {
      if (!canOpenChat(guild, c) || !readableIn(guild.id, platform, c)) continue;
      if (!firstChat) firstChat = c;
      if (!firstText && c.type === "text") firstText = c;
      if (lastId && c.id === lastId) lastHit = c;
      if (defId && c.id === defId) defHit = c;
    }
  }
  return lastHit ?? defHit ?? firstText ?? firstChat;
}

export async function selectGuild(id: string) {
  const my = ++st.epoch;
  closeUserCard();
  closeViewer();
  pauseActiveAudio();
  const idx = session.guilds.findIndex((g) => g.id === id);
  if (idx < 0) {
    setUi({ view: id, target: NONE });
    return;
  }
  const existing = session.guilds[idx];
  const platform = existing.platform ?? "kook";
  syncActivePlatform(platform);
  const gen = platformGen(platform);
  if (existing.loaded && session.access[id]?.status === "ready") {
    const pick = pickChannel(existing, platform);
    batch(() => {
      setUi({
        view: id,
        target: pick ? { kind: "channel", guildId: id, channelId: pick.id } : NONE,
      });
      if (pick) setUi("lastChannel", id, pick.id);
    });
    const accessRefresh = refreshAccess(id);
    const reloaded = reloadChannels(id);
    if (platform === "kook") void activate(id);
    else visited.add(id);
    if (pick) {
      if (!session.messages[pick.id]) await loadHistory(pick.id);
      if (my === st.epoch) readCurrent();
      await reloaded;
      return;
    }
    await Promise.all([accessRefresh, reloaded]);
    if (my === st.epoch && ui.view === id && ui.target.kind === "none") {
      const guild = guildById(id);
      const next = guild ? pickChannel(guild, platform) : undefined;
      if (next) await selectChannel(next.id);
    }
    return;
  }
  setUi({ view: id, target: NONE });
  const access = session.access[id]?.status === "ready" ? void refreshAccess(id) : loadAccess(id);
  if (existing.loaded) void reloadChannels(id);
  else {
    try {
      const groups = toGroups(await api.channels(id, scopedPlatform(platform)));
      const i = session.guilds.findIndex((g) => g.id === id);
      if (gen === platformGen(platform) && i >= 0) {
        batch(() => {
          setSession("guilds", i, "groups", reconcile(groups, { key: "id" }));
          setSession("guilds", i, "loaded", true);
          setSession("guilds", i, "failed", false);
        });
      }
    } catch (e) {
      const i = session.guilds.findIndex((g) => g.id === id);
      if (gen === platformGen(platform) && i >= 0) setSession("guilds", i, "failed", true);
      if (my === st.epoch) report(e);
    }
  }
  await access;
  if (my !== st.epoch) return;
  if (platform === "kook") void activate(id);
  else visited.add(id);
  const guild = guildById(id);
  const pick = guild ? pickChannel(guild, platform) : undefined;
  if (pick) await selectChannel(pick.id);
}

export const visited = new Set<string>();

export function activate(id: string): Promise<boolean> {
  visited.add(id);
  if (!sessionUp("kook") || activated.has(id)) return Promise.resolve(true);
  activated.add(id);
  const gen = st.account;
  return api.activateGuild(id).then(
    () => true,
    (e) => {
      activated.delete(id);
      if (gen === st.account) report(e);
      return false;
    },
  );
}

export async function selectChannel(id: string) {
  const hit = channelById(id);
  if (!hit) return;
  const guild = guildById(hit.guildId);
  if (!guild || !isChatChannel(guild, hit.channel)) return;
  const platform = guild.platform ?? "kook";
  if (!readableIn(guild.id, platform, hit.channel) || !canOpenChat(guild, hit.channel)) return;
  const my = ++st.epoch;
  closeUserCard();
  closeViewer();
  pauseActiveAudio();
  syncActivePlatform(platform);
  batch(() => {
    setUi({ view: guild.id, target: { kind: "channel", guildId: guild.id, channelId: id } });
    setUi("lastChannel", guild.id, id);
  });
  if (!session.messages[id]) await loadHistory(id);
  if (my === st.epoch) readCurrent();
}

const channelSeq = new Map<string, number>();

type ReloadSlot = {
  inFlight: Promise<void> | null;
  pending: boolean;
  tailTimer: ReturnType<typeof setTimeout> | null;
  tailPromise: Promise<void> | null;
  resolveTail: (() => void) | null;
  retryTimer: ReturnType<typeof setTimeout> | null;
  platform: Platform;
  gen: number;
};

const reloadSlots = new Map<string, ReloadSlot>();
export const RELOAD_COALESCE_MS = 120;
export const RELOAD_RETRY_DELAYS = [1200, 2500] as const;

function clearReloadTimers(slot: ReloadSlot) {
  if (slot.tailTimer !== null) {
    clearTimeout(slot.tailTimer);
    slot.tailTimer = null;
  }
  if (slot.retryTimer !== null) {
    clearTimeout(slot.retryTimer);
    slot.retryTimer = null;
  }
  const done = slot.resolveTail;
  slot.resolveTail = null;
  slot.tailPromise = null;
  done?.();
}

function cleanupSlotIfIdle(guildId: string, slot: ReloadSlot) {
  if (
    reloadSlots.get(guildId) === slot &&
    !slot.inFlight &&
    !slot.pending &&
    slot.tailTimer === null &&
    slot.retryTimer === null
  ) {
    reloadSlots.delete(guildId);
  }
}

function scheduleTailReload(guildId: string, slot: ReloadSlot) {
  if (slot.tailTimer !== null) return;
  if (slot.retryTimer !== null) {
    clearTimeout(slot.retryTimer);
    slot.retryTimer = null;
  }
  let resolveTail!: () => void;
  slot.tailPromise = new Promise<void>((r) => {
    resolveTail = r;
  });
  slot.resolveTail = resolveTail;
  slot.tailTimer = setTimeout(() => {
    slot.tailTimer = null;
    const finish = slot.resolveTail;
    slot.resolveTail = null;
    slot.tailPromise = null;
    if (
      reloadSlots.get(guildId) !== slot ||
      slot.gen !== platformGen(slot.platform) ||
      !session.guilds.some((g) => g.id === guildId)
    ) {
      finish?.();
      cleanupSlotIfIdle(guildId, slot);
      return;
    }
    void startReload(guildId, slot, 0).finally(() => finish?.());
  }, RELOAD_COALESCE_MS);
}

function scheduleRateLimitRetry(guildId: string, slot: ReloadSlot, attempt: number) {
  const delay = RELOAD_RETRY_DELAYS[attempt];
  if (delay === undefined) return;
  if (slot.retryTimer !== null) {
    clearTimeout(slot.retryTimer);
    slot.retryTimer = null;
  }
  slot.pending = false;
  slot.retryTimer = setTimeout(() => {
    slot.retryTimer = null;
    if (
      reloadSlots.get(guildId) !== slot ||
      slot.gen !== platformGen(slot.platform) ||
      !session.guilds.some((g) => g.id === guildId)
    ) {
      cleanupSlotIfIdle(guildId, slot);
      return;
    }
    void startReload(guildId, slot, attempt + 1);
  }, delay);
}

function startReload(guildId: string, slot: ReloadSlot, attempt: number): Promise<void> {
  const { platform, gen } = slot;
  const seq = (channelSeq.get(guildId) ?? 0) + 1;
  channelSeq.set(guildId, seq);
  let rateLimited = false;
  const task = (async () => {
    try {
      const groups = toGroups(await api.channels(guildId, scopedPlatform(platform)));
      const i = session.guilds.findIndex((g) => g.id === guildId);
      if (gen === platformGen(platform) && i >= 0 && channelSeq.get(guildId) === seq) {
        batch(() => {
          setSession("guilds", i, "groups", reconcile(groups, { key: "id" }));
          setSession("guilds", i, "loaded", true);
          setSession("guilds", i, "failed", false);
        });
        leaveHidden(guildId);
      }
    } catch (e) {
      if (errorKind(e) === "rate_limited") rateLimited = true;
    }
  })();
  const wrapped = task.finally(() => {
    if (slot.inFlight === wrapped) slot.inFlight = null;
    if (reloadSlots.get(guildId) !== slot || gen !== platformGen(platform)) {
      cleanupSlotIfIdle(guildId, slot);
      return;
    }
    if (rateLimited) {
      if (attempt < RELOAD_RETRY_DELAYS.length) {
        scheduleRateLimitRetry(guildId, slot, attempt);
      } else {
        slot.pending = false;
        cleanupSlotIfIdle(guildId, slot);
      }
      return;
    }
    if (slot.pending) {
      slot.pending = false;
      scheduleTailReload(guildId, slot);
      return;
    }
    cleanupSlotIfIdle(guildId, slot);
  });
  slot.inFlight = wrapped;
  return wrapped;
}

export function reloadChannels(guildId: string): Promise<void> {
  const platform = guildPlatform(guildId);
  const gen = platformGen(platform);
  let slot = reloadSlots.get(guildId);
  if (slot && (slot.gen !== gen || slot.platform !== platform)) {
    clearReloadTimers(slot);
    reloadSlots.delete(guildId);
    slot = undefined;
  }
  if (!slot) {
    slot = {
      inFlight: null,
      pending: false,
      tailTimer: null,
      tailPromise: null,
      resolveTail: null,
      retryTimer: null,
      platform,
      gen,
    };
    reloadSlots.set(guildId, slot);
  }
  if (slot.inFlight) {
    slot.pending = true;
    return slot.inFlight;
  }
  if (slot.tailTimer !== null && slot.tailPromise) {
    return slot.tailPromise;
  }
  if (slot.retryTimer !== null) {
    return Promise.resolve();
  }
  return startReload(guildId, slot, 0);
}

const pendingRefresh = new Map<string, ReturnType<typeof setTimeout>>();
export const REFRESH_DELAY = 300;
export function refreshGuild(guildId: string) {
  if (pendingRefresh.has(guildId)) return;
  const platform = guildPlatform(guildId);
  const gen = platformGen(platform);
  pendingRefresh.set(guildId, setTimeout(() => {
    pendingRefresh.delete(guildId);
    if (gen !== platformGen(platform)) return;
    void loadAccess(guildId, true);
    if (session.guilds.some((g) => g.id === guildId && g.loaded)) void reloadChannels(guildId);
  }, REFRESH_DELAY));
}

export function resetNav(platform?: Platform) {
  for (const [gid, t] of pendingRefresh) {
    if (!platform || guildPlatform(gid) === platform) {
      clearTimeout(t);
      pendingRefresh.delete(gid);
    }
  }
  for (const [gid, slot] of reloadSlots) {
    if (!platform || slot.platform === platform) {
      clearReloadTimers(slot);
      reloadSlots.delete(gid);
      channelSeq.delete(gid);
    }
  }
}

export async function retryAccess(guildId: string) {
  const my = st.epoch;
  if (!(await loadAccess(guildId, true))) return;
  if (my === st.epoch && ui.view === guildId && ui.target.kind === "none") await selectGuild(guildId);
}
