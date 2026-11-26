import { Show, createEffect, createSignal, on, onCleanup, onMount } from "solid-js";
import ChevronLeft from "lucide-solid/icons/chevron-left";
import ChevronRight from "lucide-solid/icons/chevron-right";
import X from "lucide-solid/icons/x";
import { sizeText } from "../../lib/content";
import { closeViewer, consumeReturnFocus, currentViewerItem, stepViewer, viewer } from "../../stores/mediaViewer";
import { titleTop } from "../../stores/window";
import ImageViewer from "./ImageViewer";
import VideoViewer from "./VideoViewer";

const FOCUSABLE =
  'button:not(:disabled):not([tabindex="-1"]), a[href]:not([tabindex="-1"]), input:not(:disabled):not([tabindex="-1"]), select:not(:disabled):not([tabindex="-1"]), textarea:not(:disabled):not([tabindex="-1"]), [role="slider"]:not([tabindex="-1"]), [tabindex]:not([tabindex="-1"]):not(:disabled)';

export default function MediaViewer() {
  let overlay!: HTMLDivElement;
  let rootEl: HTMLDivElement | undefined;
  let prevBtn: HTMLButtonElement | undefined;
  let nextBtn: HTMLButtonElement | undefined;
  const back = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const [meta, setMeta] = createSignal<{ width: number; height: number } | null>(null);

  const item = () => currentViewerItem();
  const hasMany = () => viewer.items.length > 1;
  const hasPrev = () => viewer.index > 0;
  const hasNext = () => viewer.index < viewer.items.length - 1;
  const itemKey = () => {
    const cur = item();
    return cur ? `${viewer.index}:${cur.src}` : "";
  };

  createEffect(on(itemKey, () => setMeta(null)));

  createEffect(on(() => [viewer.index, viewer.items.length], () => {
    queueMicrotask(() => {
      if (!overlay?.isConnected) return;
      const ae = document.activeElement;
      if (!ae || ae === document.body) {
        (rootEl ?? overlay).focus({ preventScroll: true });
      }
    });
  }, { defer: true }));

  const navigate = (delta: number, viaPointer: boolean) => {
    const wasPrev = document.activeElement === prevBtn;
    const wasNext = document.activeElement === nextBtn;
    if (!stepViewer(delta)) return;
    if (viaPointer) {
      (rootEl ?? overlay).focus({ preventScroll: true });
      return;
    }
    queueMicrotask(() => {
      if (wasPrev && !hasPrev()) {
        (hasNext() && nextBtn ? nextBtn : rootEl ?? overlay).focus({ preventScroll: true });
      } else if (wasNext && !hasNext()) {
        (hasPrev() && prevBtn ? prevBtn : rootEl ?? overlay).focus({ preventScroll: true });
      }
    });
  };

  const onKey = (e: KeyboardEvent) => {
    if (e.defaultPrevented) return;
    if (e.target instanceof Element && e.target.closest("dialog[open]")) return;
    if (e.key === "Tab") {
      const items = [...overlay.querySelectorAll<HTMLElement>(FOCUSABLE)].filter((el) => el.checkVisibility());
      const first = items[0];
      const last = items[items.length - 1];
      if (!first || !last) {
        e.preventDefault();
        (rootEl ?? overlay).focus({ preventScroll: true });
        return;
      }
      const active = document.activeElement as HTMLElement | null;
      if (!active || !items.includes(active)) {
        e.preventDefault();
        (e.shiftKey ? last : first).focus({ preventScroll: true });
        return;
      }
      if (e.shiftKey && active === first) {
        e.preventDefault();
        last.focus({ preventScroll: true });
      } else if (!e.shiftKey && active === last) {
        e.preventDefault();
        first.focus({ preventScroll: true });
      }
      return;
    }
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    const cur = item();
    if (!cur) return;
    if (e.key === "Escape") {
      e.preventDefault();
      closeViewer();
      return;
    }
    if (cur.kind === "image" && (e.key === " " || e.code === "Space")) {
      const target = e.target as HTMLElement | null;
      if (!target || target === overlay || target === rootEl || target.classList.contains("viewer-stage")) {
        e.preventDefault();
      }
      return;
    }
    if (cur.kind === "image" && hasMany()) {
      if (e.key === "ArrowLeft") {
        e.preventDefault();
        navigate(-1, false);
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        navigate(1, false);
      }
    }
  };

  onMount(() => {
    (rootEl ?? overlay).focus({ preventScroll: true });
    window.addEventListener("keydown", onKey);
  });

  onCleanup(() => {
    window.removeEventListener("keydown", onKey);
    const target = consumeReturnFocus() ?? back;
    if (target?.isConnected) {
      target.focus({ preventScroll: true });
      queueMicrotask(() => {
        if (target.isConnected && document.activeElement !== target) {
          target.focus({ preventScroll: true });
        }
      });
    }
  });

  const dims = () => {
    const m = meta();
    if (m && m.width > 0 && m.height > 0) return m;
    const cur = item();
    if (cur?.width && cur?.height) return { width: cur.width, height: cur.height };
    return null;
  };

  const titleText = () => {
    const cur = item();
    if (!cur) return "";
    return cur.name || cur.alt || (cur.kind === "video" ? "视频" : "图片");
  };

  return (
    <div
      ref={overlay}
      class="media-viewer"
      role="dialog"
      aria-modal="true"
      aria-label="媒体查看器"
      tabIndex={-1}
      style={{ "--viewer-top": `${titleTop()}px` }}
    >
      <Show when={item()}>
        {(cur) => (
          <div ref={rootEl} class="viewer-root" tabIndex={-1}>
            <div class="viewer-header" onClick={(e) => e.stopPropagation()}>
              <div class="viewer-meta">
                <span class="viewer-title">{titleText()}</span>
                <Show when={dims()}>
                  {(d) => <span class="viewer-chip">{`${d().width} × ${d().height}`}</span>}
                </Show>
                <Show when={cur().size && cur().size! > 0}>
                  <span class="viewer-chip">{sizeText(cur().size!)}</span>
                </Show>
              </div>
              <Show when={hasMany()}>
                <div class="viewer-counter">{`${viewer.index + 1} / ${viewer.items.length}`}</div>
              </Show>
              <div class="viewer-head-actions">
                <button
                  type="button"
                  class="viewer-close"
                  aria-label="关闭"
                  data-tip="关闭"
                  onClick={closeViewer}
                >
                  <X size={20} />
                </button>
              </div>
            </div>
            <Show when={cur().kind === "image"} fallback={
              <VideoViewer item={cur()} itemKey={itemKey()} onMeta={setMeta} onBackdropClick={closeViewer} />
            }>
              <ImageViewer item={cur()} itemKey={itemKey()} hasMany={hasMany()} onMeta={setMeta} onBackdropClick={closeViewer} />
            </Show>
            <Show when={hasMany()}>
              <button
                ref={prevBtn}
                type="button"
                class="viewer-nav viewer-nav-prev"
                aria-label="上一项"
                data-tip="上一项"
                disabled={!hasPrev()}
                onClick={(e) => {
                  e.stopPropagation();
                  navigate(-1, e.detail > 0);
                }}
              >
                <ChevronLeft size={26} />
              </button>
              <button
                ref={nextBtn}
                type="button"
                class="viewer-nav viewer-nav-next"
                aria-label="下一项"
                data-tip="下一项"
                disabled={!hasNext()}
                onClick={(e) => {
                  e.stopPropagation();
                  navigate(1, e.detail > 0);
                }}
              >
                <ChevronRight size={26} />
              </button>
            </Show>
          </div>
        )}
      </Show>
    </div>
  );
}
