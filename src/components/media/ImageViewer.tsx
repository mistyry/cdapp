import { Show, createEffect, createSignal, on, onCleanup, onMount } from "solid-js";
import ExternalLink from "lucide-solid/icons/external-link";
import Maximize2 from "lucide-solid/icons/maximize-2";
import Minimize2 from "lucide-solid/icons/minimize-2";
import RotateCw from "lucide-solid/icons/rotate-cw";
import ZoomIn from "lucide-solid/icons/zoom-in";
import ZoomOut from "lucide-solid/icons/zoom-out";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  clampImagePan,
  computeImageFit,
  MAX_VIEWER_SCALE,
  MIN_VIEWER_SCALE,
  resolveImageDblClickTarget,
  resolveImageToggleAction,
} from "../../lib/viewerGeom";
import type { ViewerItem } from "../../stores/mediaViewer";

const ZOOM_STEP = 1.25;
const WHEEL_STEP = 1.15;

function openExternal(url: string) {
  openUrl(url).catch(() => window.open(url, "_blank", "noopener,noreferrer"));
}

function refocusRoot(el: HTMLElement | null) {
  el?.closest<HTMLElement>(".viewer-root")?.focus({ preventScroll: true });
}

export default function ImageViewer(p: {
  item: ViewerItem;
  itemKey: string;
  hasMany: boolean;
  onMeta: (size: { width: number; height: number } | null) => void;
  onBackdropClick: () => void;
}) {
  let stageEl: HTMLDivElement | undefined;
  let imgEl: HTMLImageElement | undefined;
  let hudTimer: ReturnType<typeof setTimeout> | undefined;
  let backdropDown = false;
  let loadSeq = 0;
  let drag: { id: number; x: number; y: number; tx: number; ty: number; moved: boolean } | null = null;

  const [stageSize, setStageSize] = createSignal({ w: window.innerWidth, h: window.innerHeight });
  const [natural, setNatural] = createSignal<{ w: number; h: number } | null>(null);
  const [loading, setLoading] = createSignal(true);
  const [failed, setFailed] = createSignal(false);
  const [scale, setScale] = createSignal(1);
  const [tx, setTx] = createSignal(0);
  const [ty, setTy] = createSignal(0);
  const [rotate, setRotate] = createSignal(0);
  const [mode, setMode] = createSignal<"fit" | "custom">("fit");
  const [dragging, setDragging] = createSignal(false);
  const [hud, setHud] = createSignal("");

  const fitInfo = (nw: number, nh: number, rot: number) => {
    const s = stageSize();
    return computeImageFit(nw, nh, rot, s.w, s.h, p.hasMany);
  };

  const currentFitInfo = () => {
    const n = natural();
    return n ? fitInfo(n.w, n.h, rotate()) : { fit: 1, minScale: MIN_VIEWER_SCALE, rawFit: 1 };
  };

  const currentFit = () => currentFitInfo().fit;
  const currentMinScale = () => currentFitInfo().minScale;

  const clampPan = (x: number, y: number, s: number, rot: number) => {
    const n = natural();
    if (!n) return { tx: 0, ty: 0 };
    const st = stageSize();
    return clampImagePan(x, y, n.w, n.h, rot, s, st.w, st.h);
  };

  const flashHud = (s: number) => {
    setHud(`${Math.round(s * 100)}%`);
    clearTimeout(hudTimer);
    hudTimer = setTimeout(() => setHud(""), 900);
  };

  const applyNatural = (nw: number, nh: number, seq: number) => {
    if (seq !== loadSeq || !(nw > 0 && nh > 0)) return;
    setNatural({ w: nw, h: nh });
    setLoading(false);
    setFailed(false);
    p.onMeta({ width: nw, height: nh });
    const { fit } = fitInfo(nw, nh, rotate());
    setScale(fit);
    setTx(0);
    setTy(0);
    setMode("fit");
  };

  createEffect(on(() => p.itemKey, () => {
    const seq = ++loadSeq;
    const expectedSrc = p.item.src;
    drag = null;
    setDragging(false);
    setNatural(null);
    setLoading(true);
    setFailed(false);
    setScale(1);
    setTx(0);
    setTy(0);
    setRotate(0);
    setMode("fit");
    setHud("");
    p.onMeta(null);
    queueMicrotask(() => {
      if (seq !== loadSeq || !imgEl || imgEl.getAttribute("src") !== expectedSrc) return;
      if (imgEl.complete && imgEl.naturalWidth > 0) {
        applyNatural(imgEl.naturalWidth, imgEl.naturalHeight, seq);
      }
    });
  }));

  createEffect(() => {
    const n = natural();
    const st = stageSize();
    const many = p.hasMany;
    if (!n) return;
    if (mode() === "fit") {
      const { fit } = computeImageFit(n.w, n.h, rotate(), st.w, st.h, many);
      setScale(fit);
      setTx(0);
      setTy(0);
    } else {
      const c = clampImagePan(tx(), ty(), n.w, n.h, rotate(), scale(), st.w, st.h);
      if (c.tx !== tx()) setTx(c.tx);
      if (c.ty !== ty()) setTy(c.ty);
    }
  });

  const zoomAt = (nextScale: number, pivotX: number, pivotY: number) => {
    if (!natural()) return;
    const s0 = scale();
    const minS = currentMinScale();
    const s1 = Math.max(minS, Math.min(MAX_VIEWER_SCALE, nextScale));
    if (Math.abs(s1 - s0) < 0.0001) {
      flashHud(s1);
      return;
    }
    const ratio = s1 / s0;
    const c = clampPan(pivotX - (pivotX - tx()) * ratio, pivotY - (pivotY - ty()) * ratio, s1, rotate());
    setTx(c.tx);
    setTy(c.ty);
    setScale(s1);
    setMode("custom");
    flashHud(s1);
  };

  const resetToFit = (resetRot = false) => {
    const n = natural();
    if (!n) return;
    const nextRot = resetRot ? 0 : rotate();
    if (resetRot) setRotate(0);
    const { fit } = fitInfo(n.w, n.h, nextRot);
    setScale(fit);
    setTx(0);
    setTy(0);
    setMode("fit");
    flashHud(fit);
  };

  const toggleAction = () => resolveImageToggleAction(currentFit(), scale(), mode(), tx(), ty());

  const toggleLabel = () => {
    const act = toggleAction();
    if (act === "double") return "双倍尺寸";
    return act === "actual" ? "原始尺寸" : "适应窗口";
  };

  const onToggleScale = () => {
    const n = natural();
    if (!n) return;
    const act = toggleAction();
    if (act === "double") {
      setScale(2);
      setTx(0);
      setTy(0);
      setMode("custom");
      flashHud(2);
    } else if (act === "actual") {
      setScale(1);
      setTx(0);
      setTy(0);
      setMode("custom");
      flashHud(1);
    } else {
      resetToFit(false);
    }
  };

  const rotateCw = () => {
    const nextRot = (rotate() + 90) % 360;
    setRotate(nextRot);
    const n = natural();
    if (!n) return;
    if (mode() === "fit") {
      setScale(fitInfo(n.w, n.h, nextRot).fit);
      setTx(0);
      setTy(0);
    } else {
      const c = clampPan(tx(), ty(), scale(), nextRot);
      setTx(c.tx);
      setTy(c.ty);
    }
  };

  const onWheel = (e: WheelEvent) => {
    if (e.deltaY === 0) return;
    e.preventDefault();
    if (!natural() || !stageEl) return;
    const r = stageEl.getBoundingClientRect();
    const px = e.clientX - (r.left + r.width / 2);
    const py = e.clientY - (r.top + r.height / 2);
    const factor = e.deltaY < 0 ? WHEEL_STEP : 1 / WHEEL_STEP;
    zoomAt(scale() * factor, px, py);
  };

  const onImgPointerDown = (e: PointerEvent) => {
    if (e.button !== 0 || !natural()) return;
    e.preventDefault();
    e.stopPropagation();
    backdropDown = false;
    drag = { id: e.pointerId, x: e.clientX, y: e.clientY, tx: tx(), ty: ty(), moved: false };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
    setDragging(true);
  };

  const onImgPointerMove = (e: PointerEvent) => {
    if (!drag || drag.id !== e.pointerId) return;
    const dx = e.clientX - drag.x;
    const dy = e.clientY - drag.y;
    if (!drag.moved && Math.hypot(dx, dy) > 3) drag.moved = true;
    if (drag.moved) {
      const c = clampPan(drag.tx + dx, drag.ty + dy, scale(), rotate());
      setTx(c.tx);
      setTy(c.ty);
      setMode("custom");
    }
  };

  const endDrag = (e: PointerEvent) => {
    if (!drag || drag.id !== e.pointerId) return;
    if ((e.currentTarget as HTMLElement).hasPointerCapture(e.pointerId)) {
      (e.currentTarget as HTMLElement).releasePointerCapture(e.pointerId);
    }
    drag = null;
    setDragging(false);
  };

  const onImgDblClick = (e: MouseEvent) => {
    e.stopPropagation();
    const n = natural();
    if (!n || !stageEl) return;
    const target = resolveImageDblClickTarget(currentFit(), scale(), mode());
    if (target === "fit") {
      resetToFit(false);
      return;
    }
    const r = stageEl.getBoundingClientRect();
    const px = e.clientX - (r.left + r.width / 2);
    const py = e.clientY - (r.top + r.height / 2);
    zoomAt(target, px, py);
  };

  onMount(() => {
    const measure = () => {
      if (!stageEl) return;
      const r = stageEl.getBoundingClientRect();
      if (r.width > 0 && r.height > 0) setStageSize({ w: r.width, h: r.height });
    };
    measure();
    const ro = new ResizeObserver(measure);
    if (stageEl) ro.observe(stageEl);

    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.ctrlKey || e.metaKey || e.altKey) return;
      if (e.target instanceof Element && e.target.closest("dialog[open]")) return;
      if (e.key === "+" || e.key === "=") {
        e.preventDefault();
        zoomAt(scale() * ZOOM_STEP, 0, 0);
      } else if (e.key === "-") {
        e.preventDefault();
        zoomAt(scale() / ZOOM_STEP, 0, 0);
      } else if (e.key === "0") {
        e.preventDefault();
        resetToFit(true);
      } else if (e.key === "r" || e.key === "R") {
        e.preventDefault();
        rotateCw();
      }
    };
    const el = stageEl;
    if (el) el.addEventListener("wheel", onWheel, { passive: false });
    window.addEventListener("keydown", onKey);
    onCleanup(() => {
      ro.disconnect();
      if (el) el.removeEventListener("wheel", onWheel);
      window.removeEventListener("keydown", onKey);
      clearTimeout(hudTimer);
    });
  });

  const extUrl = () => p.item.linkUrl ?? p.item.src;

  return (
    <>
      <div
        ref={stageEl}
        class="viewer-stage"
        onPointerDown={(e) => { backdropDown = e.target === stageEl; }}
        onClick={(e) => {
          if (backdropDown && e.target === stageEl) p.onBackdropClick();
          backdropDown = false;
        }}
      >
        <Show when={loading() && !failed()}>
          <div class="viewer-spinner" role="status" aria-label="加载中" />
        </Show>
        <Show
          when={!failed()}
          fallback={
            <div class="viewer-error" onClick={(e) => e.stopPropagation()}>
              <p>图片无法加载</p>
              <button type="button" class="viewer-error-btn" onClick={() => openExternal(extUrl())}>
                在浏览器打开
              </button>
            </div>
          }
        >
          <div
            class={`viewer-img-wrap ${dragging() ? "dragging" : ""}`}
            style={{
              transform: `translate3d(${tx()}px, ${ty()}px, 0) scale(${scale()}) rotate(${rotate()}deg)`,
              visibility: loading() ? "hidden" : "visible",
            }}
            onPointerDown={onImgPointerDown}
            onPointerMove={onImgPointerMove}
            onPointerUp={endDrag}
            onPointerCancel={endDrag}
            onDblClick={onImgDblClick}
            onClick={(e) => e.stopPropagation()}
          >
            <img
              ref={imgEl}
              class="viewer-img"
              src={p.item.src}
              alt={p.item.alt ?? ""}
              referrerPolicy="no-referrer"
              draggable={false}
              style={natural() ? { width: `${natural()!.w}px`, height: `${natural()!.h}px` } : undefined}
              onLoad={(e) => {
                if (e.currentTarget !== imgEl || e.currentTarget.getAttribute("src") !== p.item.src) return;
                applyNatural(e.currentTarget.naturalWidth, e.currentTarget.naturalHeight, loadSeq);
              }}
              onError={(e) => {
                if (e.currentTarget !== imgEl || e.currentTarget.getAttribute("src") !== p.item.src) return;
                setLoading(false);
                setFailed(true);
              }}
            />
          </div>
        </Show>
        <Show when={hud()}>
          <div class="viewer-zoom-hud" aria-live="polite">{hud()}</div>
        </Show>
      </div>
      <div class="viewer-toolbar" onClick={(e) => e.stopPropagation()}>
        <button
          type="button"
          class="viewer-tool-btn"
          aria-label="缩小"
          data-tip="缩小"
          disabled={!natural() || scale() <= currentMinScale() + 0.0005}
          onClick={(e) => {
            zoomAt(scale() / ZOOM_STEP, 0, 0);
            if (e.detail > 0) refocusRoot(e.currentTarget);
          }}
        >
          <ZoomOut size={18} />
        </button>
        <span class="viewer-zoom-pct">{`${Math.round(scale() * 100)}%`}</span>
        <button
          type="button"
          class="viewer-tool-btn"
          aria-label="放大"
          data-tip="放大"
          disabled={!natural() || scale() >= MAX_VIEWER_SCALE - 0.001}
          onClick={(e) => {
            zoomAt(scale() * ZOOM_STEP, 0, 0);
            if (e.detail > 0) refocusRoot(e.currentTarget);
          }}
        >
          <ZoomIn size={18} />
        </button>
        <div class="viewer-tool-sep" />
        <button
          type="button"
          class="viewer-tool-btn"
          aria-label={toggleLabel()}
          data-tip={toggleLabel()}
          disabled={!natural()}
          onClick={(e) => {
            onToggleScale();
            if (e.detail > 0) refocusRoot(e.currentTarget);
          }}
        >
          <Show when={toggleAction() !== "fit"} fallback={<Minimize2 size={18} />}>
            <Maximize2 size={18} />
          </Show>
        </button>
        <button
          type="button"
          class="viewer-tool-btn"
          aria-label="顺时针旋转"
          data-tip="顺时针旋转"
          disabled={!natural()}
          onClick={(e) => {
            rotateCw();
            if (e.detail > 0) refocusRoot(e.currentTarget);
          }}
        >
          <RotateCw size={18} />
        </button>
        <div class="viewer-tool-sep" />
        <button
          type="button"
          class="viewer-tool-btn"
          aria-label="在浏览器打开"
          data-tip="在浏览器打开"
          onClick={(e) => {
            openExternal(extUrl());
            if (e.detail > 0) refocusRoot(e.currentTarget);
          }}
        >
          <ExternalLink size={18} />
        </button>
      </div>
    </>
  );
}
