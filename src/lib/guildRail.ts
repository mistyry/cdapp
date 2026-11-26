import type { Platform } from "./api";
import type { FolderDto, RailItem } from "./guildFolders";

export const KOOK_FOLDER_DEFAULT_COLOR = 9408511;
export const KOOK_FOLDER_COLORS = [9408511, 0xff8080, 0xff80ff, 6730751, 3591294] as const;
export const MAX_FOLDER_NAME: Record<Platform, number> = { kook: 32, oopz: 20 };

export type UnifiedRailItem =
  | { kind: "guild"; id: string; platform: Platform; key: string }
  | { kind: "folder"; id: string; name: string; color: number | null; guildIds: string[]; platform: Platform; key: string };

export type DragSource =
  | { kind: "guild"; platform: Platform; guildId: string; fromFolderId: string | null }
  | { kind: "folder"; platform: Platform; folderId: string };

export type DropTarget =
  | { kind: "top"; key: string; platform: Platform; itemKind: "guild" | "folder"; id: string }
  | { kind: "member"; platform: Platform; folderId: string; guildId: string };

export type DropZone = "before" | "into" | "after";

export type DropResult = {
  rail: UnifiedRailItem[];
  nextKeys: string[];
  changedPlatforms: Platform[];
  createdFolderId?: string;
};

export function folderColorHex(color: number | null): string {
  const c = color != null && Number.isFinite(color) && color >= 0 && color <= 0xffffff ? Math.trunc(color) : KOOK_FOLDER_DEFAULT_COLOR;
  return `#${c.toString(16).padStart(6, "0")}`;
}

export function parseHexColor(hex: string): number | null {
  const clean = hex.trim().replace(/^#/, "");
  if (!/^[0-9a-fA-F]{6}$/.test(clean)) return null;
  return Number.parseInt(clean, 16);
}

export function railScope(kookId?: string | null, oopzId?: string | null): string {
  const k = kookId?.trim() ?? "";
  const o = oopzId?.trim() ?? "";
  return k && o ? `k:${k}|o:${o}` : "";
}

export function railItemKey(platform: Platform, item: Pick<RailItem, "kind" | "id">): string {
  return `${platform}:${item.kind === "folder" ? "f" : "g"}:${item.id}`;
}

export function isTempFolderId(id: string): boolean {
  return id.startsWith("new-");
}

function keyPlatform(key: string): Platform | null {
  if (key.startsWith("kook:")) return "kook";
  if (key.startsWith("oopz:")) return "oopz";
  return null;
}

export function generateFolderId(
  platform: Platform,
  existing: ReadonlySet<string>,
  now = Date.now(),
  rand: () => number = Math.random,
): string {
  if (platform === "oopz") {
    let ts = Math.max(1, Math.trunc(now));
    while (existing.has(`new-${ts}`)) ts++;
    return `new-${ts}`;
  }
  for (let i = 0; i < 64; i++) {
    const n = 10_000_000 + Math.floor(rand() * 89_999_999);
    const id = String(n);
    if (!existing.has(id)) return id;
  }
  let fallback = 10_000_000;
  while (existing.has(String(fallback))) fallback++;
  return String(fallback);
}

export function extractPlatformFolders(rail: readonly UnifiedRailItem[], platform: Platform): FolderDto[] {
  const out: FolderDto[] = [];
  for (const item of rail) {
    if (item.platform !== platform) continue;
    if (item.kind === "guild") {
      out.push({ id: "", name: "", color: null, guildIds: [item.id] });
    } else if (item.guildIds.length) {
      out.push({ id: item.id, name: item.name, color: item.color, guildIds: [...item.guildIds] });
    }
  }
  return out;
}

export function foldersEqual(a: readonly FolderDto[], b: readonly FolderDto[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const x = a[i];
    const y = b[i];
    if (x.id !== y.id || x.name !== y.name || x.color !== y.color || x.guildIds.length !== y.guildIds.length) return false;
    for (let j = 0; j < x.guildIds.length; j++) if (x.guildIds[j] !== y.guildIds[j]) return false;
  }
  return true;
}

function unifiedEqual(a: readonly UnifiedRailItem[], b: readonly UnifiedRailItem[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    const x = a[i];
    const y = b[i];
    if (x.kind !== y.kind || x.platform !== y.platform || x.id !== y.id || x.key !== y.key) return false;
    if (x.kind === "folder" && y.kind === "folder") {
      if (x.name !== y.name || x.color !== y.color || x.guildIds.length !== y.guildIds.length) return false;
      for (let j = 0; j < x.guildIds.length; j++) if (x.guildIds[j] !== y.guildIds[j]) return false;
    }
  }
  return true;
}

function wrapRail(platform: Platform, rail: readonly RailItem[]): UnifiedRailItem[] {
  return rail.map((item) =>
    item.kind === "folder"
      ? { kind: "folder", id: item.id, name: item.name, color: item.color, guildIds: [...item.guildIds], platform, key: railItemKey(platform, item) }
      : { kind: "guild", id: item.id, platform, key: railItemKey(platform, item) },
  );
}

export function mergeUnifiedRail(
  kookRail: readonly RailItem[],
  oopzRail: readonly RailItem[],
  savedOrder: readonly string[],
): UnifiedRailItem[] {
  const kookItems = wrapRail("kook", kookRail);
  const oopzItems = wrapRail("oopz", oopzRail);
  if (!kookItems.length) return oopzItems;
  if (!oopzItems.length) return kookItems;
  if (!savedOrder.length) return [...kookItems, ...oopzItems];

  const keyToTarget = new Map<string, string>();
  const register = (list: readonly UnifiedRailItem[]) => {
    for (const item of list) {
      keyToTarget.set(item.key, item.key);
      if (item.kind === "folder") {
        for (const gid of item.guildIds) {
          const memberKey = `${item.platform}:g:${gid}`;
          if (!keyToTarget.has(memberKey)) keyToTarget.set(memberKey, item.key);
        }
      }
    }
  };
  register(kookItems);
  register(oopzItems);

  const matchedTargets = new Set<string>();
  const matchedByPlatform: Record<Platform, number> = { kook: 0, oopz: 0 };
  const unmatchedFolders: Record<Platform, number> = { kook: 0, oopz: 0 };
  const seenSaved = new Set<string>();
  for (const rawKey of savedOrder) {
    if (seenSaved.has(rawKey)) continue;
    seenSaved.add(rawKey);
    const target = keyToTarget.get(rawKey);
    if (target) {
      if (!matchedTargets.has(target)) {
        matchedTargets.add(target);
        const p = keyPlatform(target);
        if (p) matchedByPlatform[p]++;
      }
      continue;
    }
    const p = keyPlatform(rawKey);
    if (p && rawKey.startsWith(`${p}:f:`)) unmatchedFolders[p]++;
  }

  const remExtra: Record<Platform, number> = {
    kook: kookItems.length - matchedByPlatform.kook,
    oopz: oopzItems.length - matchedByPlatform.oopz,
  };
  const remUnmatchedFolders: Record<Platform, number> = { ...unmatchedFolders };

  const slots: Platform[] = [];
  const emittedTargets = new Set<string>();
  const seenSecond = new Set<string>();
  for (const rawKey of savedOrder) {
    if (seenSecond.has(rawKey)) continue;
    seenSecond.add(rawKey);
    const target = keyToTarget.get(rawKey);
    if (target) {
      if (!emittedTargets.has(target)) {
        emittedTargets.add(target);
        const p = keyPlatform(target);
        if (p) slots.push(p);
      }
      continue;
    }
    const p = keyPlatform(rawKey);
    if (!p || remExtra[p] <= 0) continue;
    if (rawKey.startsWith(`${p}:f:`)) {
      remUnmatchedFolders[p]--;
      const count = remUnmatchedFolders[p] <= 0 ? remExtra[p] : 1;
      for (let i = 0; i < count; i++) {
        slots.push(p);
        remExtra[p]--;
      }
    } else {
      slots.push(p);
      remExtra[p]--;
    }
  }

  const out: UnifiedRailItem[] = [];
  let ki = 0;
  let oi = 0;
  for (const p of slots) {
    if (p === "kook" && ki < kookItems.length) out.push(kookItems[ki++]);
    else if (p === "oopz" && oi < oopzItems.length) out.push(oopzItems[oi++]);
  }
  while (ki < kookItems.length) out.push(kookItems[ki++]);
  while (oi < oopzItems.length) out.push(oopzItems[oi++]);
  return out;
}

export function canDropOn(source: DragSource, target: DropTarget, zone: DropZone): boolean {
  if (zone === "into") {
    if (source.kind !== "guild" || target.kind !== "top" || source.platform !== target.platform) return false;
    if (target.itemKind === "guild" && target.id === source.guildId) return false;
    if (target.itemKind === "folder" && source.fromFolderId === target.id) return false;
    return true;
  }
  if (target.kind === "member") {
    if (source.kind !== "guild" || source.platform !== target.platform) return false;
    return target.guildId !== source.guildId;
  }
  if (source.kind === "folder") {
    return !(target.itemKind === "folder" && target.platform === source.platform && target.id === source.folderId);
  }
  return !(target.itemKind === "guild" && target.platform === source.platform && target.id === source.guildId);
}

function cloneRail(rail: readonly UnifiedRailItem[]): UnifiedRailItem[] {
  return rail.map((item) => (item.kind === "folder" ? { ...item, guildIds: [...item.guildIds] } : { ...item }));
}

export function applyRailDrop(
  rail: readonly UnifiedRailItem[],
  source: DragSource,
  target: DropTarget,
  zone: DropZone,
  opts?: { now?: number; rand?: () => number },
): DropResult | null {
  if (!canDropOn(source, target, zone)) return null;
  const items = cloneRail(rail);
  let createdFolderId: string | undefined;

  if (
    source.kind === "guild" &&
    source.fromFolderId &&
    target.kind === "top" &&
    target.itemKind === "folder" &&
    target.platform === source.platform &&
    target.id === source.fromFolderId &&
    (zone === "before" || zone === "after")
  ) {
    const fi = items.findIndex((it) => it.kind === "folder" && it.platform === source.platform && it.id === source.fromFolderId);
    if (fi < 0) return null;
    const folder = items[fi];
    if (folder.kind === "folder" && folder.guildIds.length === 1 && folder.guildIds[0] === source.guildId) {
      items[fi] = {
        kind: "guild",
        id: source.guildId,
        platform: source.platform,
        key: railItemKey(source.platform, { kind: "guild", id: source.guildId }),
      };
      return finishDrop(rail, items, createdFolderId);
    }
  }

  let movedItem: UnifiedRailItem | null = null;
  if (source.kind === "folder") {
    const fi = items.findIndex((it) => it.kind === "folder" && it.platform === source.platform && it.id === source.folderId);
    if (fi < 0) return null;
    movedItem = items.splice(fi, 1)[0];
  } else {
    let removed = false;
    for (let i = 0; i < items.length; i++) {
      const it = items[i];
      if (it.platform !== source.platform) continue;
      if (it.kind === "guild" && it.id === source.guildId) {
        items.splice(i, 1);
        removed = true;
        break;
      }
      if (it.kind === "folder") {
        const mi = it.guildIds.indexOf(source.guildId);
        if (mi >= 0) {
          it.guildIds.splice(mi, 1);
          if (!it.guildIds.length) items.splice(i, 1);
          removed = true;
          break;
        }
      }
    }
    if (!removed) return null;
    movedItem = {
      kind: "guild",
      id: source.guildId,
      platform: source.platform,
      key: railItemKey(source.platform, { kind: "guild", id: source.guildId }),
    };
  }

  if (zone === "into" && source.kind === "guild" && target.kind === "top") {
    const ti = items.findIndex((it) => it.key === target.key);
    if (ti < 0) return null;
    const hit = items[ti];
    if (hit.kind === "guild") {
      const existing = new Set<string>();
      for (const it of rail) if (it.platform === source.platform && it.kind === "folder") existing.add(it.id);
      const id = generateFolderId(source.platform, existing, opts?.now, opts?.rand);
      createdFolderId = id;
      items[ti] = {
        kind: "folder",
        id,
        name: "",
        color: source.platform === "kook" ? KOOK_FOLDER_DEFAULT_COLOR : null,
        guildIds: [hit.id, source.guildId],
        platform: source.platform,
        key: railItemKey(source.platform, { kind: "folder", id }),
      };
    } else {
      hit.guildIds.push(source.guildId);
    }
  } else if (target.kind === "member" && source.kind === "guild") {
    const folder = items.find((it) => it.kind === "folder" && it.platform === target.platform && it.id === target.folderId);
    if (!folder || folder.kind !== "folder") return null;
    const mi = folder.guildIds.indexOf(target.guildId);
    if (mi < 0) return null;
    folder.guildIds.splice(zone === "before" ? mi : mi + 1, 0, source.guildId);
  } else if (target.kind === "top") {
    const ti = items.findIndex((it) => it.key === target.key);
    if (ti < 0) return null;
    items.splice(zone === "before" ? ti : ti + 1, 0, movedItem);
  } else {
    return null;
  }

  return finishDrop(rail, items, createdFolderId);
}

function finishDrop(
  before: readonly UnifiedRailItem[],
  after: UnifiedRailItem[],
  createdFolderId?: string,
): DropResult | null {
  if (unifiedEqual(before, after)) return null;
  const changedPlatforms: Platform[] = [];
  for (const p of ["kook", "oopz"] as const) {
    if (!foldersEqual(extractPlatformFolders(before, p), extractPlatformFolders(after, p))) {
      changedPlatforms.push(p);
    }
  }
  return {
    rail: after,
    nextKeys: after.map((it) => it.key),
    changedPlatforms,
    ...(createdFolderId ? { createdFolderId } : {}),
  };
}

export function dissolveFolderInRail(
  rail: readonly UnifiedRailItem[],
  platform: Platform,
  folderId: string,
): { rail: UnifiedRailItem[]; nextKeys: string[]; folders: FolderDto[] } | null {
  const fi = rail.findIndex((it) => it.kind === "folder" && it.platform === platform && it.id === folderId);
  if (fi < 0) return null;
  const target = rail[fi];
  if (target.kind !== "folder") return null;
  const items = cloneRail(rail);
  const unpacked: UnifiedRailItem[] = target.guildIds.map((id) => ({
    kind: "guild",
    id,
    platform,
    key: railItemKey(platform, { kind: "guild", id }),
  }));
  items.splice(fi, 1, ...unpacked);
  return {
    rail: items,
    nextKeys: items.map((it) => it.key),
    folders: extractPlatformFolders(items, platform),
  };
}

export function replaceFolderIdInOrder(order: readonly string[], platform: Platform, oldId: string, newId: string): string[] {
  const from = `${platform}:f:${oldId}`;
  const to = `${platform}:f:${newId}`;
  return order.map((k) => (k === from ? to : k));
}

export function resolveOopzCreatedFolderId(saved: readonly FolderDto[], oldId: string, memberIds: readonly string[]): string | null {
  const want = new Set(memberIds);
  for (const f of saved) {
    if (!f.id || f.id === oldId || isTempFolderId(f.id)) continue;
    if (f.guildIds.length === want.size && f.guildIds.every((id) => want.has(id))) return f.id;
  }
  for (const f of saved) {
    if (!f.id || f.id === oldId || isTempFolderId(f.id)) continue;
    if (memberIds.every((id) => f.guildIds.includes(id))) return f.id;
  }
  return null;
}
