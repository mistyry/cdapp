import { createSignal, onCleanup } from "solid-js";
import type { Platform } from "../../../lib/api";
import { canDropOn, type DragSource, type DropTarget, type DropZone } from "../../../lib/guildRail";

export type DragHover = {
  target: DropTarget;
  zone: DropZone;
};

export type ActiveDrag = {
  source: DragSource;
  x: number;
  y: number;
};

const DRAG_THRESHOLD = 5;
const EDGE_RATIO = 0.28;
const SCROLL_ZONE = 48;
const SCROLL_SPEED = 8;

type PendingDrag = {
  source: DragSource;
  pointerId: number;
  startX: number;
  startY: number;
  active: boolean;
};

function readTopTarget(el: Element): DropTarget | null {
  const key = el.getAttribute("data-rail-top-wrap") ?? "";
  const platform = el.getAttribute("data-rail-platform") as Platform | null;
  const itemKind = el.getAttribute("data-rail-kind") as "guild" | "folder" | null;
  const id = el.getAttribute("data-rail-id") ?? "";
  if (!key || (platform !== "kook" && platform !== "oopz") || (itemKind !== "guild" && itemKind !== "folder") || !id) {
    return null;
  }
  return { kind: "top", key, platform, itemKind, id };
}

function hitTest(scrollEl: HTMLElement, source: DragSource, clientX: number, clientY: number): DragHover | null {
  const bar = scrollEl.closest(".guildbar") ?? scrollEl;
  const barRect = bar.getBoundingClientRect();
  if (clientX < barRect.left - 48 || clientX > barRect.right + 120) return null;

  const wraps = Array.from(scrollEl.querySelectorAll<HTMLElement>("[data-rail-top-wrap]"));
  if (!wraps.length) return null;

  let hit: HTMLElement | null = null;
  let aboveFirst = false;
  let belowLast = false;

  const firstRect = wraps[0].getBoundingClientRect();
  const lastRect = wraps[wraps.length - 1].getBoundingClientRect();
  if (clientY < firstRect.top) {
    hit = wraps[0];
    aboveFirst = true;
  } else if (clientY > lastRect.bottom) {
    hit = wraps[wraps.length - 1];
    belowLast = true;
  } else {
    for (const w of wraps) {
      const r = w.getBoundingClientRect();
      if (clientY >= r.top && clientY <= r.bottom) {
        hit = w;
        break;
      }
    }
    if (!hit) {
      let bestDist = Number.POSITIVE_INFINITY;
      for (const w of wraps) {
        const r = w.getBoundingClientRect();
        const mid = (r.top + r.bottom) / 2;
        const d = Math.abs(clientY - mid);
        if (d < bestDist) {
          bestDist = d;
          hit = w;
        }
      }
    }
  }
  if (!hit) return null;

  const topTarget = readTopTarget(hit);
  if (!topTarget || topTarget.kind !== "top") return null;

  if (aboveFirst) {
    return canDropOn(source, topTarget, "before") ? { target: topTarget, zone: "before" } : null;
  }
  if (belowLast) {
    return canDropOn(source, topTarget, "after") ? { target: topTarget, zone: "after" } : null;
  }

  const wrapRect = hit.getBoundingClientRect();
  const samePlatformGuild = source.kind === "guild" && source.platform === topTarget.platform;
  const isOpenFolder = topTarget.itemKind === "folder" && hit.classList.contains("open");

  if (isOpenFolder && samePlatformGuild) {
    const head = hit.querySelector<HTMLElement>(".folder-head");
    const headRect = head?.getBoundingClientRect();
    if (headRect && clientY <= headRect.bottom) {
      const ratio = (clientY - headRect.top) / Math.max(1, headRect.height);
      if (source.fromFolderId === topTarget.id) {
        if (ratio < 0.5) {
          return canDropOn(source, topTarget, "before") ? { target: topTarget, zone: "before" } : null;
        }
        const firstMember = hit.querySelector<HTMLElement>("[data-rail-member-id]");
        const firstId = firstMember?.getAttribute("data-rail-member-id") ?? "";
        if (!firstId) return null;
        const memberTarget: DropTarget = {
          kind: "member",
          platform: topTarget.platform,
          folderId: topTarget.id,
          guildId: firstId,
        };
        return canDropOn(source, memberTarget, "before") ? { target: memberTarget, zone: "before" } : null;
      }
      const zone: DropZone = ratio < EDGE_RATIO ? "before" : "into";
      return canDropOn(source, topTarget, zone) ? { target: topTarget, zone } : null;
    }

    const members = Array.from(hit.querySelectorAll<HTMLElement>("[data-rail-member-id]"));
    if (members.length) {
      const lastMemberRect = members[members.length - 1].getBoundingClientRect();
      if (clientY > lastMemberRect.bottom + 2) {
        return canDropOn(source, topTarget, "after") ? { target: topTarget, zone: "after" } : null;
      }
      let mHit = members[members.length - 1];
      for (const m of members) {
        const mr = m.getBoundingClientRect();
        if (clientY <= mr.bottom) {
          mHit = m;
          break;
        }
      }
      const gid = mHit.getAttribute("data-rail-member-id") ?? "";
      if (!gid) return null;
      const mr = mHit.getBoundingClientRect();
      const ratio = (clientY - mr.top) / Math.max(1, mr.height);
      const zone: DropZone = ratio < 0.5 ? "before" : "after";
      const memberTarget: DropTarget = {
        kind: "member",
        platform: topTarget.platform,
        folderId: topTarget.id,
        guildId: gid,
      };
      return canDropOn(source, memberTarget, zone) ? { target: memberTarget, zone } : null;
    }
  }

  const ratio = (clientY - wrapRect.top) / Math.max(1, wrapRect.height);
  if (samePlatformGuild && !isOpenFolder && canDropOn(source, topTarget, "into")) {
    if (ratio >= EDGE_RATIO && ratio <= 1 - EDGE_RATIO) {
      return { target: topTarget, zone: "into" };
    }
  }

  const zone: DropZone = ratio < 0.5 ? "before" : "after";
  return canDropOn(source, topTarget, zone) ? { target: topTarget, zone } : null;
}

export function useGuildDrag(
  getScrollEl: () => HTMLElement | undefined,
  onDrop: (source: DragSource, target: DropTarget, zone: DropZone) => void,
) {
  const [active, setActive] = createSignal<ActiveDrag | null>(null);
  const [hover, setHover] = createSignal<DragHover | null>(null);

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
      setHover(hitTest(el, pending.source, lastX, lastY));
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
    document.body.classList.remove("guild-dragging");
    pending = null;
    setActive(null);
    setHover(null);
  };

  const onMove = (e: PointerEvent) => {
    if (!pending || e.pointerId !== pending.pointerId) return;
    lastX = e.clientX;
    lastY = e.clientY;
    if (!pending.active) {
      if (Math.hypot(e.clientX - pending.startX, e.clientY - pending.startY) < DRAG_THRESHOLD) return;
      pending.active = true;
      document.body.classList.add("guild-dragging");
      window.getSelection()?.removeAllRanges();
    }
    e.preventDefault();
    setActive({ source: pending.source, x: e.clientX, y: e.clientY });
    const el = getScrollEl();
    if (el) {
      setHover(hitTest(el, pending.source, e.clientX, e.clientY));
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
    if (cur.active) armClickSuppress();
    teardown();
    if (cur.active && curHover) onDrop(cur.source, curHover.target, curHover.zone);
  };

  const onCancel = () => {
    if (pending?.active) armClickSuppress();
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

  const start = (e: PointerEvent, source: DragSource) => {
    if (e.button !== 0 || e.ctrlKey || e.metaKey || e.altKey) return;
    if (!(e.target as Element | null)?.closest(".guild-btn, .folder-btn")) return;
    teardown();
    pending = { source, pointerId: e.pointerId, startX: e.clientX, startY: e.clientY, active: false };
    lastX = e.clientX;
    lastY = e.clientY;
    window.addEventListener("pointermove", onMove, true);
    window.addEventListener("pointerup", onUp, true);
    window.addEventListener("pointercancel", onCancel, true);
    window.addEventListener("keydown", onKey, true);
    window.addEventListener("blur", onCancel);
  };

  const isSource = (source: DragSource): boolean => {
    const a = active();
    if (!a || a.source.kind !== source.kind || a.source.platform !== source.platform) return false;
    return a.source.kind === "folder" && source.kind === "folder"
      ? a.source.folderId === source.folderId
      : a.source.kind === "guild" && source.kind === "guild" && a.source.guildId === source.guildId;
  };

  const topZone = (key: string): DropZone | null => {
    const h = hover();
    return h && h.target.kind === "top" && h.target.key === key ? h.zone : null;
  };

  const memberZone = (platform: Platform, folderId: string, guildId: string): "before" | "after" | null => {
    const h = hover();
    if (!h || h.target.kind !== "member") return null;
    if (h.target.platform !== platform || h.target.folderId !== folderId || h.target.guildId !== guildId) return null;
    return h.zone === "before" || h.zone === "after" ? h.zone : null;
  };

  const wasRecentDrag = () => suppressClick;

  return { active, hover, start, isSource, topZone, memberZone, wasRecentDrag };
}
