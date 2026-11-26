import { api, errorText, type GuildFolderInput, type Platform } from "../../lib/api";
import { buildRail, parseFolders, readOpen, writeOpen, type FolderDto, type RailItem } from "../../lib/guildFolders";
import {
  applyRailDrop,
  dissolveFolderInRail,
  extractPlatformFolders,
  isTempFolderId,
  MAX_FOLDER_NAME,
  mergeUnifiedRail,
  railScope,
  replaceFolderIdInOrder,
  resolveOopzCreatedFolderId,
  type DragSource,
  type DropTarget,
  type DropZone,
  type UnifiedRailItem,
} from "../../lib/guildRail";
import { dualLoggedIn, platformGen, platformMeId, report, scopedPlatform, session, setSession } from "./state";

type CommittedSnapshot = {
  folders: FolderDto[] | null;
  order: string[];
  open: string[];
};

const inFlight: Record<Platform, number> = { kook: 0, oopz: 0 };
const mutSeq: Record<Platform, number> = { kook: 0, oopz: 0 };
const committed: Partial<Record<Platform, CommittedSnapshot>> = {};
const openOwner: Record<Platform, string> = { kook: "", oopz: "" };
const openSeq: Record<Platform, number> = { kook: 0, oopz: 0 };
let railOrderScope = "";
let railOrderSeq = 0;
let railWritePending: Promise<void> | null = null;

function toFolderDtos(list: readonly GuildFolderInput[] | null | undefined): FolderDto[] {
  if (!Array.isArray(list)) return [];
  return list.map((f) => ({
    id: String(f.id ?? ""),
    name: typeof f.name === "string" ? f.name : "",
    color: typeof f.color === "number" && Number.isFinite(f.color) ? f.color : null,
    guildIds: Array.isArray(f.guildIds) ? f.guildIds.map(String) : [],
  }));
}

function cloneFolders(list: readonly FolderDto[] | null): FolderDto[] | null {
  return list ? list.map((f) => ({ ...f, guildIds: [...f.guildIds] })) : null;
}

function setPlatformFolders(platform: Platform, folders: FolderDto[] | null) {
  if (platform === "oopz") setSession("oopzFolders", folders);
  else setSession("folders", folders);
}

function getPlatformFolders(platform: Platform): FolderDto[] | null {
  return platform === "oopz" ? session.oopzFolders : session.folders;
}

function hasPendingOopzTempFolder(): boolean {
  return inFlight.oopz > 0 && Boolean(session.oopzFolders?.some((f) => isTempFolderId(f.id)));
}

function setOpenFolders(platform: Platform, ids: readonly string[]) {
  const unique = [...new Set(ids)].slice(0, 256);
  setSession("openFolders", platform, unique);
  const uid = platformMeId(platform);
  if (uid) writeOpen(uid, unique);
}

function captureCommitted(platform: Platform): CommittedSnapshot {
  if (inFlight[platform] === 0 || !committed[platform]) {
    committed[platform] = {
      folders: cloneFolders(getPlatformFolders(platform)),
      order: [...session.railOrder],
      open: [...session.openFolders[platform]],
    };
  }
  return committed[platform]!;
}

export function resetFolderState(platform?: Platform) {
  if (!platform || platform === "kook") {
    inFlight.kook = 0;
    mutSeq.kook++;
    delete committed.kook;
    openOwner.kook = "";
    openSeq.kook++;
  }
  if (!platform || platform === "oopz") {
    inFlight.oopz = 0;
    mutSeq.oopz++;
    delete committed.oopz;
    openOwner.oopz = "";
    openSeq.oopz++;
  }
  railOrderScope = "";
  railOrderSeq++;
}

export async function loadOpenFolders(platform: Platform, uid: string) {
  if (!uid) {
    openOwner[platform] = "";
    openSeq[platform]++;
    setSession("openFolders", platform, []);
    return;
  }
  if (openOwner[platform] === uid) return;
  openOwner[platform] = uid;
  const seq = ++openSeq[platform];
  try {
    const ids = await readOpen(uid);
    if (openOwner[platform] === uid && openSeq[platform] === seq) {
      setSession("openFolders", platform, ids);
    }
  } catch {
    if (openOwner[platform] === uid && openSeq[platform] === seq) openOwner[platform] = "";
  }
}

export function toggleFolderOpen(platform: Platform, folderId: string) {
  const cur = session.openFolders[platform];
  const next = cur.includes(folderId) ? cur.filter((x) => x !== folderId) : [...cur, folderId];
  setOpenFolders(platform, next);
}

export function expandAllFolders() {
  const rail = currentUnifiedRail();
  for (const p of ["kook", "oopz"] as const) {
    if (!platformMeId(p)) continue;
    const ids = rail.filter((it) => it.platform === p && it.kind === "folder").map((it) => it.id);
    if (ids.length) setOpenFolders(p, ids);
  }
}

export function collapseAllFolders() {
  for (const p of ["kook", "oopz"] as const) {
    if (session.openFolders[p].length) setOpenFolders(p, []);
  }
}

export async function loadRailOrder() {
  const scope = railScope(session.me?.id, session.oopz?.uid);
  if (!scope) {
    railOrderScope = "";
    railOrderSeq++;
    setSession("railOrder", []);
    return;
  }
  if (railOrderScope === scope) return;
  railOrderScope = scope;
  const seq = ++railOrderSeq;
  try {
    const raw = await api.railOrder(scope);
    if (railOrderScope !== scope || railOrderSeq !== seq) return;
    const clean = Array.isArray(raw) ? raw.filter((x): x is string => typeof x === "string") : [];
    setSession("railOrder", clean);
  } catch {
    if (railOrderScope === scope && railOrderSeq === seq) railOrderScope = "";
  }
}

function persistRailOrder(order: string[]) {
  const scope = railScope(session.me?.id, session.oopz?.uid);
  if (!scope) return;
  railOrderScope = scope;
  railOrderSeq++;
  const copy = [...order];
  setSession("railOrder", copy);
  const send = () => api.setRailOrder(scope, copy).catch(() => {});
  const pending = railWritePending ? railWritePending.then(send, send) : send();
  railWritePending = pending;
  void pending.finally(() => {
    if (railWritePending === pending) railWritePending = null;
  });
}

export function platformRail(platform: Platform): RailItem[] {
  const ids = session.guilds.filter((g) => (g.platform ?? "kook") === platform).map((g) => g.id);
  const folders = platform === "oopz" ? session.oopzFolders : session.folders;
  return buildRail(ids, folders);
}

export function currentUnifiedRail(): UnifiedRailItem[] {
  const kook = session.me ? platformRail("kook") : [];
  const oopz = session.oopz ? platformRail("oopz") : [];
  return mergeUnifiedRail(kook, oopz, session.railOrder);
}

export function applyRemoteKookFolders(raw: unknown) {
  if (!session.me || inFlight.kook > 0) return;
  const parsed = parseFolders(raw);
  setSession({ folders: parsed, foldersFailed: false });
  const existing = new Set(parsed.filter((f) => f.id).map((f) => f.id));
  const pruned = session.openFolders.kook.filter((id) => existing.has(id));
  if (pruned.length !== session.openFolders.kook.length) setOpenFolders("kook", pruned);
}

function migrateOopzFolderId(oldId: string, newId: string) {
  if (!oldId || !newId || oldId === newId) return;
  const curFolders = session.oopzFolders;
  if (curFolders?.some((f) => f.id === oldId)) {
    setSession(
      "oopzFolders",
      curFolders.map((f) => (f.id === oldId ? { ...f, id: newId } : f)),
    );
  }
  const curOpen = session.openFolders.oopz;
  if (curOpen.includes(oldId)) {
    setOpenFolders(
      "oopz",
      curOpen.map((id) => (id === oldId ? newId : id)),
    );
  }
  const curOrder = session.railOrder;
  const oldKey = `oopz:f:${oldId}`;
  if (curOrder.includes(oldKey)) {
    persistRailOrder(replaceFolderIdInOrder(curOrder, "oopz", oldId, newId));
  }
}

export async function commitRailDrop(
  source: DragSource,
  target: DropTarget,
  zone: DropZone,
  opts?: { now?: number; rand?: () => number },
): Promise<boolean> {
  const rail = currentUnifiedRail();
  const result = applyRailDrop(rail, source, target, zone, opts);
  if (!result) return false;

  if (result.changedPlatforms.includes("kook") && (session.foldersFailed || session.folders === null)) {
    setSession("error", "请先重新加载服务器文件夹");
    return false;
  }
  if (result.changedPlatforms.includes("oopz") && hasPendingOopzTempFolder()) {
    setSession("error", "分组正在同步");
    return false;
  }

  for (const p of result.changedPlatforms) {
    captureCommitted(p);
    setPlatformFolders(p, extractPlatformFolders(result.rail, p));
    const existing = new Set(result.rail.filter((it) => it.platform === p && it.kind === "folder").map((it) => it.id));
    const pruned = session.openFolders[p].filter((id) => existing.has(id));
    if (pruned.length !== session.openFolders[p].length) setOpenFolders(p, pruned);
  }
  if (dualLoggedIn()) persistRailOrder(result.nextKeys);
  if (!result.changedPlatforms.length) return true;

  let ok = true;
  await Promise.all(
    result.changedPlatforms.map(async (p) => {
      const gen = platformGen(p);
      const seq = ++mutSeq[p];
      const nextFolders = extractPlatformFolders(result.rail, p);
      const createdId = p === "oopz" && result.createdFolderId && isTempFolderId(result.createdFolderId)
        ? result.createdFolderId
        : undefined;
      const createdMembers = createdId
        ? nextFolders.find((f) => f.id === createdId)?.guildIds ?? []
        : [];
      inFlight[p]++;
      try {
        const saved = toFolderDtos(await api.sortGuilds(nextFolders, scopedPlatform(p)));
        if (gen !== platformGen(p)) return;
        const realId = createdId ? resolveOopzCreatedFolderId(saved, createdId, createdMembers) : null;
        if (seq === mutSeq[p]) {
          delete committed[p];
          if (saved.length) setPlatformFolders(p, saved);
          if (createdId && realId) migrateOopzFolderId(createdId, realId);
        } else {
          if (saved.length) {
            committed[p] = {
              folders: cloneFolders(saved),
              order: createdId && realId ? replaceFolderIdInOrder(result.nextKeys, "oopz", createdId, realId) : [...result.nextKeys],
              open: [...session.openFolders[p]],
            };
          }
          if (createdId && realId) migrateOopzFolderId(createdId, realId);
        }
      } catch (e) {
        ok = false;
        if (gen !== platformGen(p) || seq !== mutSeq[p]) return;
        const base = committed[p];
        delete committed[p];
        if (base) {
          setPlatformFolders(p, base.folders);
          setOpenFolders(p, base.open);
          if (dualLoggedIn()) persistRailOrder(base.order);
        }
        report(e);
      } finally {
        inFlight[p] = Math.max(0, inFlight[p] - 1);
      }
    }),
  );
  return ok;
}

export async function dissolveFolder(platform: Platform, folderId: string): Promise<boolean> {
  if (platform === "kook" && (session.foldersFailed || session.folders === null)) {
    setSession("error", "请先重新加载服务器文件夹");
    return false;
  }
  if (platform === "oopz" && (isTempFolderId(folderId) || hasPendingOopzTempFolder())) {
    setSession("error", "分组正在同步");
    return false;
  }
  const rail = currentUnifiedRail();
  const res = dissolveFolderInRail(rail, platform, folderId);
  if (!res) return false;

  captureCommitted(platform);
  const prevOpen = [...session.openFolders[platform]];
  const gen = platformGen(platform);
  const seq = ++mutSeq[platform];

  setPlatformFolders(platform, res.folders);
  if (prevOpen.includes(folderId)) {
    setOpenFolders(
      platform,
      prevOpen.filter((id) => id !== folderId),
    );
  }
  if (dualLoggedIn()) persistRailOrder(res.nextKeys);

  inFlight[platform]++;
  try {
    const saved = toFolderDtos(await api.sortGuilds(res.folders, scopedPlatform(platform)));
    if (gen === platformGen(platform)) {
      if (seq === mutSeq[platform]) {
        delete committed[platform];
        if (saved.length) setPlatformFolders(platform, saved);
      } else if (saved.length) {
        committed[platform] = {
          folders: cloneFolders(saved),
          order: [...res.nextKeys],
          open: [...session.openFolders[platform]],
        };
      }
    }
    return true;
  } catch (e) {
    if (gen === platformGen(platform) && seq === mutSeq[platform]) {
      const base = committed[platform];
      delete committed[platform];
      if (base) {
        setPlatformFolders(platform, base.folders);
        setOpenFolders(platform, base.open);
        if (dualLoggedIn()) persistRailOrder(base.order);
      }
      report(e);
    }
    return false;
  } finally {
    inFlight[platform] = Math.max(0, inFlight[platform] - 1);
  }
}

export async function updateFolderSettings(
  platform: Platform,
  folderId: string,
  name: string,
  color: number | null,
): Promise<string | null> {
  if (platform === "kook" && (session.foldersFailed || session.folders === null)) {
    return "请先重新加载服务器文件夹";
  }
  if (platform === "oopz" && isTempFolderId(folderId)) {
    return "分组正在同步";
  }
  const limit = MAX_FOLDER_NAME[platform];
  if ([...name].length > limit) return `文件夹名称最多 ${limit} 个字符`;

  const rail = currentUnifiedRail();
  const folders = extractPlatformFolders(rail, platform);
  if (!folders.some((f) => f.id === folderId)) return "未找到目标文件夹";

  const gen = platformGen(platform);
  const seq = ++mutSeq[platform];
  const sendColor = platform === "kook" ? color : null;
  inFlight[platform]++;
  try {
    const saved = toFolderDtos(await api.updateGuildFolder(folderId, name, sendColor, folders, scopedPlatform(platform)));
    if (gen === platformGen(platform) && seq === mutSeq[platform]) {
      delete committed[platform];
      if (saved.length) setPlatformFolders(platform, saved);
      else {
        setPlatformFolders(
          platform,
          folders.map((f) => (f.id === folderId ? { ...f, name, color: sendColor ?? f.color } : f)),
        );
      }
    }
    return null;
  } catch (e) {
    return errorText(e);
  } finally {
    inFlight[platform] = Math.max(0, inFlight[platform] - 1);
  }
}
