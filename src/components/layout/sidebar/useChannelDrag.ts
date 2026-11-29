import { createSignal, onCleanup } from "solid-js";
import type { Platform } from "../../../lib/api";
import {
  planChannelDrop,
  type ChannelBucket,
  type ChannelDragSource,
  type ChannelDropTarget,
  type ChannelDropZone,
  type ChannelSortPlan,
} from "../../../lib/channelSort";
import type { Group } from "../../../stores/types";

export type ChannelDragHover = {
  target: ChannelDropTarget;
  zone: ChannelDropZone;
  plan: ChannelSortPlan;
};

export type ActiveChannelDrag = {
  guildId: string;
  source: ChannelDragSource;
  label: string;
  x: number;
  y: number;
};

const DRAG_THRESHOLD = 5;
const SCROLL_ZONE = 44;
const SCROLL_SPEED = 8;

type PendingDrag = {
  guildId: string;
  source: ChannelDragSource;
  label: string;
  pointerId: number;
  startX: number;
  startY: number;
  active: boolean;
};

function readElementTarget(el: Element): ChannelDropTarget | null {
  const kind = el.getAttribute("data-ch-drag-kind");
  if (kind === "loose") return { kind: "loose" };
  if (kind === "category") {
    const groupId = el.getAttribute("data-ch-drag-id") ?? "";
    return groupId ? { kind: "category", groupId } : null;
  }
  if (kind === "channel") {
    const channelId = el.getAttribute("data-ch-drag-id") ?? "";
    const bucket = el.getAttribute("data-ch-drag-bucket") as ChannelBucket | null;
    if (!channelId || (bucket !== "text" && bucket !== "voice")) return null;
    const rawGroup = el.getAttribute("data-ch-drag-group") ?? "";
    return { kind: "channel", channelId, groupId: rawGroup || null, bucket };
  }
  return null;
}

function tryPlan(
  platform: Platform,
  groups: readonly Group[],
  source: ChannelDragSource,
  target: ChannelDropTarget,
  zone: ChannelDropZone,
): ChannelDragHover | null {
  const plan = planChannelDrop(platform, groups, source, target, zone);
  return plan ? { target, zone, plan } : null;
}

function hitTest(
  scrollEl: HTMLElement,
  platform: Platform,
  groups: readonly Group[],
  source: ChannelDragSource,
  clientX: number,
  clientY: number,
): ChannelDragHover | null {
  const bar = scrollEl.closest(".sidebar") ?? scrollEl;
  const barRect = bar.getBoundingClientRect();
  if (clientX < barRect.left - 32 || clientX > barRect.right + 80) return null;

  if (source.kind === "category") {
    const nodes = Array.from(scrollEl.querySelectorAll<HTMLElement>('[data-ch-drag-kind="category"]'));
    if (!nodes.length) return null;
    let best: HTMLElement | null = null;
    let bestDist = Number.POSITIVE_INFINITY;
    for (const node of nodes) {
      const r = node.getBoundingClientRect();
      if (clientY >= r.top && clientY <= r.bottom) {
        best = node;
        break;
      }
      const mid = (r.top + r.bottom) / 2;
      const d = Math.abs(clientY - mid);
      if (d < bestDist) {
        bestDist = d;
        best = node;
      }
    }
    if (!best) return null;
    const target = readElementTarget(best);
    if (!target || target.kind !== "category") return null;
    const r = best.getBoundingClientRect();
    const zone: ChannelDropZone = clientY < (r.top + r.bottom) / 2 ? "before" : "after";
    return tryPlan(platform, groups, source, target, zone);
  }

  const scope = scrollEl.closest(".channel-list-wrap") ?? bar;
  const looseEl = scope.querySelector<HTMLElement>('[data-ch-drag-kind="loose"]');
  if (looseEl) {
    const lr = looseEl.getBoundingClientRect();
    if (lr.height > 0 && clientY <= lr.bottom) {
      const looseHover = tryPlan(platform, groups, source, { kind: "loose" }, "into");
      if (looseHover) return looseHover;
    }
  }

  const nodes = Array.from(scope.querySelectorAll<HTMLElement>("[data-ch-drag-kind]"));
  if (!nodes.length) return null;

  for (const node of nodes) {
    const r = node.getBoundingClientRect();
    if (clientY < r.top || clientY > r.bottom) continue;
    const target = readElementTarget(node);
    if (!target) continue;
    if (target.kind === "loose" || target.kind === "category") {
      return tryPlan(platform, groups, source, target, "into");
    }
    const zone: ChannelDropZone = clientY < (r.top + r.bottom) / 2 ? "before" : "after";
    const direct = tryPlan(platform, groups, source, target, zone);
    if (direct) return direct;
    if (target.groupId && target.groupId !== source.groupId) {
      return tryPlan(platform, groups, source, { kind: "category", groupId: target.groupId }, "into");
    }
    if (target.groupId === null && source.groupId !== null) {
      return tryPlan(platform, groups, source, { kind: "loose" }, "into");
    }
    return null;
  }

  let bestHover: ChannelDragHover | null = null;
  let bestDist = Number.POSITIVE_INFINITY;
  for (const node of nodes) {
    const target = readElementTarget(node);
    if (!target) continue;
    const r = node.getBoundingClientRect();
    const mid = (r.top + r.bottom) / 2;
    const dist = Math.abs(clientY - mid);
    if (dist >= bestDist) continue;
    const zone: ChannelDropZone =
      target.kind === "channel" ? (clientY < mid ? "before" : "after") : "into";
    const candidate = tryPlan(platform, groups, source, target, zone);
    if (candidate) {
      bestDist = dist;
      bestHover = candidate;
    }
  }
  return bestHover;
}

export function useChannelDrag(
  getScrollEl: () => HTMLElement | undefined,
  getGuildId: () => string,
  getPlatform: () => Platform,
  getGroups: () => readonly Group[],
  onDrop: (plan: ChannelSortPlan, dragGuildId: string) => void,
) {
  const [active, setActive] = createSignal<ActiveChannelDrag | null>(null);
  const [hover, setHover] = createSignal<ChannelDragHover | null>(null);

  let pending: PendingDrag | null = null;
  let suppressClick = false;
  let clearSuppressTimer: ReturnType<typeof setTimeout> | undefined;
  let rafId = 0;
  let lastX = 0;
  let lastY = 0;

  const stopClick = (e: MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    suppressClick = false;
    clearTimeout(clearSuppressTimer);
    clearSuppressTimer = undefined;
  };

  const armClickSuppress = () => {
    suppressClick = true;
    clearTimeout(clearSuppressTimer);
    window.removeEventListener("click", stopClick, true);
    window.addEventListener("click", stopClick, { capture: true, once: true });
    clearSuppressTimer = setTimeout(() => {
      suppressClick = false;
      window.removeEventListener("click", stopClick, true);
      clearSuppressTimer = undefined;
    }, 0);
  };

  const stopScroll = () => {
    if (rafId) {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }
  };

  const stepScroll = () => {
    rafId = 0;
    if (!pending?.active) return;
    if (pending.guildId !== getGuildId()) {
      teardown();
      return;
    }
    const el = getScrollEl();
    if (!el) return;
    const r = el.getBoundingClientRect();
    let delta = 0;
    if (lastY < r.top + SCROLL_ZONE) delta = -SCROLL_SPEED;
    else if (lastY > r.bottom - SCROLL_ZONE) delta = SCROLL_SPEED;
    if (!delta) return;
    const before = el.scrollTop;
    el.scrollTop += delta;
    if (el.scrollTop !== before) {
      setHover(hitTest(el, getPlatform(), getGroups(), pending.source, lastX, lastY));
    }
    rafId = requestAnimationFrame(stepScroll);
  };

  const teardown = () => {
    stopScroll();
    window.removeEventListener("pointermove", onMove, true);
    window.removeEventListener("pointerup", onUp, true);
    window.removeEventListener("pointercancel", onCancel, true);
    window.removeEventListener("keydown", onKey, true);
    window.removeEventListener("blur", onCancel);
    document.body.classList.remove("channel-dragging");
    pending = null;
    setActive(null);
    setHover(null);
  };

  const onMove = (e: PointerEvent) => {
    if (!pending || e.pointerId !== pending.pointerId) return;
    if (pending.guildId !== getGuildId()) {
      teardown();
      return;
    }
    lastX = e.clientX;
    lastY = e.clientY;
    if (!pending.active) {
      if (Math.hypot(e.clientX - pending.startX, e.clientY - pending.startY) < DRAG_THRESHOLD) return;
      pending.active = true;
      document.body.classList.add("channel-dragging");
      window.getSelection()?.removeAllRanges();
    }
    e.preventDefault();
    setActive({
      guildId: pending.guildId,
      source: pending.source,
      label: pending.label,
      x: e.clientX,
      y: e.clientY,
    });
    const el = getScrollEl();
    if (el) {
      setHover(hitTest(el, getPlatform(), getGroups(), pending.source, e.clientX, e.clientY));
      const r = el.getBoundingClientRect();
      if ((e.clientY < r.top + SCROLL_ZONE || e.clientY > r.bottom - SCROLL_ZONE) && !rafId) {
        rafId = requestAnimationFrame(stepScroll);
      } else if (e.clientY >= r.top + SCROLL_ZONE && e.clientY <= r.bottom - SCROLL_ZONE) {
        stopScroll();
      }
    }
  };

  const onUp = (e: PointerEvent) => {
    if (!pending || e.pointerId !== pending.pointerId) return;
    const cur = pending;
    const curHover = hover();
    const sameGuild = cur.guildId === getGuildId();
    if (cur.active) armClickSuppress();
    teardown();
    if (cur.active && curHover && sameGuild) onDrop(curHover.plan, cur.guildId);
  };

  const onCancel = () => {
    if (pending?.active) armClickSuppress();
    teardown();
  };

  const cancel = () => {
    teardown();
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape" || !pending) return;
    e.preventDefault();
    e.stopPropagation();
    onCancel();
  };

  onCleanup(() => {
    clearTimeout(clearSuppressTimer);
    window.removeEventListener("click", stopClick, true);
    teardown();
  });

  const start = (e: PointerEvent, source: ChannelDragSource, label: string) => {
    if (e.button !== 0 || e.ctrlKey || e.metaKey || e.altKey) return;
    const targetEl = e.target as Element | null;
    if (targetEl?.closest(".group-add-btn, .channel-chat-btn, .voice-member")) return;
    const guildId = getGuildId();
    if (!guildId) return;
    teardown();
    pending = {
      guildId,
      source,
      label,
      pointerId: e.pointerId,
      startX: e.clientX,
      startY: e.clientY,
      active: false,
    };
    lastX = e.clientX;
    lastY = e.clientY;
    window.addEventListener("pointermove", onMove, true);
    window.addEventListener("pointerup", onUp, true);
    window.addEventListener("pointercancel", onCancel, true);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("blur", onCancel);
  };

  const isSourceCategory = (groupId: string) => {
    const a = active();
    return Boolean(a && a.source.kind === "category" && a.source.groupId === groupId);
  };

  const isSourceChannel = (channelId: string) => {
    const a = active();
    return Boolean(a && a.source.kind === "channel" && a.source.channelId === channelId);
  };

  const categoryDropZone = (groupId: string): ChannelDropZone | null => {
    const h = hover();
    return h && h.target.kind === "category" && h.target.groupId === groupId ? h.zone : null;
  };

  const channelDropZone = (channelId: string): "before" | "after" | null => {
    const h = hover();
    if (!h || h.target.kind !== "channel" || h.target.channelId !== channelId) return null;
    return h.zone === "before" || h.zone === "after" ? h.zone : null;
  };

  const looseDropActive = () => {
    const h = hover();
    return Boolean(h && h.target.kind === "loose" && h.zone === "into");
  };

  const wasRecentDrag = () => suppressClick;

  return {
    active,
    hover,
    start,
    cancel,
    isSourceCategory,
    isSourceChannel,
    categoryDropZone,
    channelDropZone,
    looseDropActive,
    wasRecentDrag,
  };
}
