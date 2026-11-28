import { batch } from "solid-js";
import { reconcile } from "solid-js/store";
import { api, type Platform, type Raw } from "../../lib/api";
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
export async function reloadChannels(guildId: string) {
  const platform = guildPlatform(guildId);
  const gen = platformGen(platform);
  const seq = (channelSeq.get(guildId) ?? 0) + 1;
  channelSeq.set(guildId, seq);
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
  } catch {
  }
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

export function resetNav() {
  for (const t of pendingRefresh.values()) clearTimeout(t);
  pendingRefresh.clear();
}

export async function retryAccess(guildId: string) {
  const my = st.epoch;
  if (!(await loadAccess(guildId, true))) return;
  if (my === st.epoch && ui.view === guildId && ui.target.kind === "none") await selectGuild(guildId);
}
