import type { Platform } from "./api";
import type { Channel, Group } from "../stores/types";

export type ChannelBucket = "text" | "voice";

export type ChannelDragSource =
  | { kind: "category"; groupId: string }
  | { kind: "channel"; channelId: string; groupId: string | null; bucket: ChannelBucket };

export type ChannelDropTarget =
  | { kind: "category"; groupId: string }
  | { kind: "channel"; channelId: string; groupId: string | null; bucket: ChannelBucket }
  | { kind: "loose" };

export type ChannelDropZone = "before" | "after" | "into";

export type ChannelSortPlan =
  | { kind: "kook_sort"; channelId: string; level: number; parentId: string; askSync: boolean }
  | { kind: "oopz_group_drag"; groups: string[] }
  | { kind: "oopz_channel_drag"; channelId: string; groupId: string | null; channels: string[] };

export function isSortableChannel(ch: Pick<Channel, "type" | "article">): boolean {
  return ch.type === "text" || ch.type === "voice" || Boolean(ch.article);
}

export function channelBucket(ch: Pick<Channel, "type" | "article">): ChannelBucket {
  return ch.type === "voice" ? "voice" : "text";
}

function looseChannels(groups: readonly Group[]): Channel[] {
  const out: Channel[] = [];
  for (const g of groups) {
    if (g.loose) out.push(...g.channels);
  }
  return out;
}

function customGroups(groups: readonly Group[]): Group[] {
  return groups.filter((g) => !g.loose);
}

function containerChannels(groups: readonly Group[], groupId: string | null): Channel[] {
  if (groupId === null) return looseChannels(groups);
  return groups.find((g) => !g.loose && g.id === groupId)?.channels ?? [];
}

function bucketChannelIds(channels: readonly Channel[], bucket: ChannelBucket): string[] {
  const out: string[] = [];
  for (const ch of channels) {
    if (isSortableChannel(ch) && channelBucket(ch) === bucket) out.push(ch.id);
  }
  return out;
}

function arraysEqual(a: readonly string[], b: readonly string[]): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i++) {
    if (a[i] !== b[i]) return false;
  }
  return true;
}

export function canChannelDrop(
  source: ChannelDragSource,
  target: ChannelDropTarget,
  zone: ChannelDropZone,
): boolean {
  if (source.kind === "category") {
    if (target.kind !== "category") return false;
    if (zone !== "before" && zone !== "after") return false;
    return target.groupId !== source.groupId;
  }
  if (target.kind === "channel") {
    if (zone !== "before" && zone !== "after") return false;
    if (target.channelId === source.channelId) return false;
    return target.bucket === source.bucket;
  }
  if (target.kind === "category") {
    return zone === "into" && target.groupId !== source.groupId;
  }
  return zone === "into" && source.groupId !== null;
}

export function planChannelDrop(
  platform: Platform,
  groups: readonly Group[],
  source: ChannelDragSource,
  target: ChannelDropTarget,
  zone: ChannelDropZone,
): ChannelSortPlan | null {
  if (!canChannelDrop(source, target, zone)) return null;

  if (source.kind === "category" && target.kind === "category") {
    const cats = customGroups(groups).map((g) => g.id);
    if (!cats.includes(source.groupId)) return null;
    const rest = cats.filter((id) => id !== source.groupId);
    const tIdx = rest.indexOf(target.groupId);
    if (tIdx < 0) return null;
    const insertIdx = zone === "before" ? tIdx : tIdx + 1;
    const nextCats = [...rest.slice(0, insertIdx), source.groupId, ...rest.slice(insertIdx)];
    if (arraysEqual(cats, nextCats)) return null;
    if (platform === "oopz") {
      return { kind: "oopz_group_drag", groups: nextCats };
    }
    const looseCount = looseChannels(groups).length;
    return {
      kind: "kook_sort",
      channelId: source.groupId,
      level: looseCount + insertIdx + 1,
      parentId: "0",
      askSync: false,
    };
  }

  if (source.kind !== "channel") return null;

  const targetGroupId: string | null =
    target.kind === "loose" ? null : target.groupId;

  const exists =
    targetGroupId === null || groups.some((g) => !g.loose && g.id === targetGroupId);
  if (!exists) return null;

  const targetAll = containerChannels(groups, targetGroupId);
  const textIds = bucketChannelIds(targetAll, "text");
  const voiceIds = bucketChannelIds(targetAll, "voice");
  const curBucketIds = source.bucket === "text" ? textIds : voiceIds;
  const rest = curBucketIds.filter((id) => id !== source.channelId);

  let insertIdx: number;
  if (zone === "into") {
    insertIdx = rest.length;
  } else if (target.kind === "channel") {
    const tIdx = rest.indexOf(target.channelId);
    if (tIdx < 0) return null;
    insertIdx = zone === "before" ? tIdx : tIdx + 1;
  } else {
    return null;
  }

  const nextBucketIds = [
    ...rest.slice(0, insertIdx),
    source.channelId,
    ...rest.slice(insertIdx),
  ];

  if (targetGroupId === source.groupId && arraysEqual(curBucketIds, nextBucketIds)) {
    return null;
  }

  if (platform === "oopz") {
    return {
      kind: "oopz_channel_drag",
      channelId: source.channelId,
      groupId: targetGroupId,
      channels: nextBucketIds,
    };
  }

  const level = source.bucket === "voice" ? textIds.length + insertIdx + 1 : insertIdx + 1;
  return {
    kind: "kook_sort",
    channelId: source.channelId,
    level,
    parentId: targetGroupId ?? "0",
    askSync: Boolean(targetGroupId && targetGroupId !== source.groupId),
  };
}

function reorderContainerBucket(
  channels: readonly Channel[],
  moved: Channel,
  bucket: ChannelBucket,
  orderedIds: readonly string[],
): Channel[] {
  const byId = new Map<string, Channel>();
  for (const ch of channels) byId.set(ch.id, ch);
  byId.set(moved.id, moved);
  const nextBucket: Channel[] = [];
  for (const id of orderedIds) {
    const ch = byId.get(id);
    if (ch) nextBucket.push(ch);
  }
  const otherText = channels.filter(
    (c) => c.id !== moved.id && isSortableChannel(c) && channelBucket(c) === "text",
  );
  const otherVoice = channels.filter(
    (c) => c.id !== moved.id && isSortableChannel(c) && channelBucket(c) === "voice",
  );
  const nonSortable = channels.filter((c) => c.id !== moved.id && !isSortableChannel(c));
  return bucket === "text"
    ? [...nextBucket, ...otherVoice, ...nonSortable]
    : [...otherText, ...nextBucket, ...nonSortable];
}

export function previewChannelSort(
  groups: readonly Group[],
  plan: ChannelSortPlan,
): Group[] {
  const loose = looseChannels(groups);
  const cats = customGroups(groups).map((g) => ({ ...g, channels: [...g.channels] }));

  if (plan.kind === "oopz_group_drag") {
    const byId = new Map(cats.map((g) => [g.id, g]));
    const reordered: Group[] = [];
    for (const id of plan.groups) {
      const g = byId.get(id);
      if (g) {
        reordered.push(g);
        byId.delete(id);
      }
    }
    for (const g of byId.values()) reordered.push(g);
    return loose.length ? [{ id: "_0", name: "", loose: true, channels: loose }, ...reordered] : reordered;
  }

  if (plan.kind === "kook_sort") {
    const catIdx = cats.findIndex((g) => g.id === plan.channelId);
    if (catIdx >= 0) {
      const [movedCat] = cats.splice(catIdx, 1);
      const insertIdx = Math.max(0, Math.min(plan.level - loose.length - 1, cats.length));
      cats.splice(insertIdx, 0, movedCat);
      return loose.length ? [{ id: "_0", name: "", loose: true, channels: loose }, ...cats] : cats;
    }
  }

  const channelId = plan.channelId;
  let moved: Channel | null = null;
  const nextLoose = loose.filter((c) => {
    if (c.id === channelId) {
      moved = c;
      return false;
    }
    return true;
  });
  for (const g of cats) {
    g.channels = g.channels.filter((c) => {
      if (c.id === channelId) {
        moved = c;
        return false;
      }
      return true;
    });
  }
  if (!moved) return groups.map((g) => ({ ...g, channels: [...g.channels] }));
  const found: Channel = moved;
  const bucket = channelBucket(found);
  const targetGroupId =
    plan.kind === "oopz_channel_drag"
      ? plan.groupId
      : plan.parentId === "0"
        ? null
        : plan.parentId;
  const updatedChannel: Channel = { ...found, parentId: targetGroupId };

  const applyTo = (existing: Channel[]): Channel[] => {
    if (plan.kind === "oopz_channel_drag") {
      return reorderContainerBucket(existing, updatedChannel, bucket, plan.channels);
    }
    const textIds = bucketChannelIds(existing, "text");
    const voiceIds = bucketChannelIds(existing, "voice");
    const curIds = bucket === "text" ? textIds : voiceIds;
    const rawIdx = bucket === "voice" ? plan.level - textIds.length - 1 : plan.level - 1;
    const insertIdx = Math.max(0, Math.min(rawIdx, curIds.length));
    const ordered = [...curIds.slice(0, insertIdx), updatedChannel.id, ...curIds.slice(insertIdx)];
    return reorderContainerBucket(existing, updatedChannel, bucket, ordered);
  };

  let finalLoose = nextLoose;
  if (targetGroupId === null) {
    finalLoose = applyTo(nextLoose);
  } else {
    const targetCat = cats.find((g) => g.id === targetGroupId);
    if (targetCat) targetCat.channels = applyTo(targetCat.channels);
  }
  return finalLoose.length ? [{ id: "_0", name: "", loose: true, channels: finalLoose }, ...cats] : cats;
}
