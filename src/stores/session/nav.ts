import { api, type Platform, type Raw } from "../../lib/api";
import { parseFolders, type FolderDto } from "../../lib/guildFolders";
import { closeViewer, pauseActiveAudio } from "../mediaViewer";
import { ui, setUi, NONE, DM_VIEW } from "../ui";
import { canOpenChat, leaveHidden, loadAccess, readable, refreshAccess } from "./access";
import { toGroups } from "./convert";
import { loadDms } from "./dm";
import { loadHistory } from "./history";
import { channelById, guildOf, guildPlatform, platformGen, platformMeId, report, scopedPlatform, session, sessionUp, setSession, st } from "./state";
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
  closeViewer();
  pauseActiveAudio();
  setUi({ view: DM_VIEW, target: NONE });
  if (!session.dmList.loaded && !session.dmList.loading) void loadDms();
}

export async function selectGuild(id: string) {
  const my = ++st.epoch;
  closeViewer();
  pauseActiveAudio();
  setUi({ view: id, target: NONE });
  const idx = session.guilds.findIndex((g) => g.id === id);
  if (idx < 0) return;
  const platform = guildPlatform(id);
  syncActivePlatform(platform);
  const gen = platformGen(platform);
  const access = session.access[id]?.status === "ready" ? void refreshAccess(id) : loadAccess(id);
  if (session.guilds[idx].loaded) void reloadChannels(id);
  else {
    try {
      const groups = toGroups(await api.channels(id, scopedPlatform(platform)));
      const i = session.guilds.findIndex((g) => g.id === id);
      if (gen === platformGen(platform) && i >= 0) setSession("guilds", i, { groups, loaded: true, failed: false });
    } catch (e) {
      const i = session.guilds.findIndex((g) => g.id === id);
      if (gen === platformGen(platform) && i >= 0) setSession("guilds", i, "failed", true);
      if (my === st.epoch) report(e);
    }
  }
  await access;
  if (my !== st.epoch) return;
  if (platform === "kook") activate(id);
  else visited.add(id);
  const guild = session.guilds.find((g) => g.id === id);
  const allChats = guild ? guild.groups.flatMap((g) => g.channels).filter((c) => canOpenChat(guild, c) && readable(c.id)) : [];
  const texts = allChats.filter((c) => c.type === "text");
  const def = session.access[id]?.data?.defaultChannelId;
  const pick = allChats.find((c) => c.id === ui.lastChannel[id]) ?? (def ? allChats.find((c) => c.id === def) : undefined) ?? texts[0] ?? allChats[0];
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
  const guild = guildOf(id);
  if (!guild) return;
  const hit = channelById(id);
  if (!hit || !readable(id) || !canOpenChat(guild, hit.channel)) return;
  const my = ++st.epoch;
  closeViewer();
  pauseActiveAudio();
  syncActivePlatform(guild.platform ?? "kook");
  setUi({ view: guild.id, target: { kind: "channel", guildId: guild.id, channelId: id } });
  setUi("lastChannel", guild.id, id);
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
      setSession("guilds", i, { groups, loaded: true, failed: false });
      leaveHidden();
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
