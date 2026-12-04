import { For, Show, createEffect, createMemo, createSignal, on, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import Eye from "lucide-solid/icons/eye";
import {
  VIEWER_STRIP_GAP,
  fitViewerAvatars,
  placeViewerPop,
  resolveViewerList,
  viewerCountText,
  viewerTitleText,
  type PopRect,
} from "../../lib/screenViewers";
import { channelById, channelPlatform, liveOf, pwPrompt, session } from "../../stores/session";
import { share } from "../../stores/share";
import { ui } from "../../stores/ui";
import { viewer } from "../../stores/mediaViewer";
import { voice, voicePlatform } from "../../stores/voice";
import { watch, watchingSelf } from "../../stores/watch";
import { titleTop } from "../../stores/window";
import Avatar from "../common/Avatar";

const BAR_SAFETY_GAP = 4;

export default function ScreenViewers(p: {
  bar: () => HTMLDivElement | undefined;
  onOpen: (open: boolean) => void;
  volOpen?: () => boolean;
}) {
  let wrap!: HTMLDivElement;
  let countBtn!: HTMLButtonElement;
  let pop: HTMLDivElement | undefined;
  let list: HTMLDivElement | undefined;

  const [open, setOpen] = createSignal(false);
  const [maxAvatars, setMaxAvatars] = createSignal(0);
  const [pos, setPos] = createSignal<PopRect>({ left: 8, bottom: 52, width: 228, maxHeight: 280 });

  createEffect(() => p.onOpen(open()));
  onCleanup(() => p.onOpen(false));

  const viewers = createMemo(() => {
    const raw = watchingSelf() ? share.viewers : watch.viewers;
    const excludeId = watchingSelf() ? (voice.me?.id ?? "") : watch.userId;
    const entry = channelById(watch.channelId);
    const members = entry && session.members?.guildId === entry.guildId ? session.members.items : undefined;
    const platform = voice.channelId === watch.channelId ? voicePlatform() : channelPlatform(watch.channelId);
    const mePid = platform === "oopz" && voice.me && session.oopz?.uid === voice.me.id ? session.oopz.pid || undefined : undefined;
    const me = voice.me
      ? { id: voice.me.id, name: voice.me.name, avatar: voice.me.avatar, pid: mePid, commonId: mePid }
      : null;
    return resolveViewerList(raw, excludeId, {
      me,
      peers: voice.peers,
      channelUsers: entry?.channel.users,
      members,
    });
  });

  const limit = () =>
    (watchingSelf() ? share.viewerLimit : watch.viewerLimit) ||
    liveOf(watch.channelId, watch.userId)?.audienceLimit ||
    0;

  const shown = createMemo(() => viewers().slice(0, maxAvatars()));

  const measure = () => {
    const barEl = p.bar();
    if (!barEl || !wrap || !countBtn) return;
    const cs = getComputedStyle(barEl);
    const pad = (parseFloat(cs.paddingLeft) || 0) + (parseFloat(cs.paddingRight) || 0);
    const gap = parseFloat(cs.columnGap || cs.gap) || 4;
    const children = [...barEl.children] as HTMLElement[];
    let fixed = pad;
    for (const child of children) {
      if (child === wrap || child.classList.contains("stage-gap")) continue;
      fixed += child.getBoundingClientRect().width;
    }
    const gaps = Math.max(0, children.length - 1) * gap;
    const countW = Math.ceil(countBtn.getBoundingClientRect().width);
    const avail = Math.floor(barEl.clientWidth - fixed - gaps - countW - VIEWER_STRIP_GAP - BAR_SAFETY_GAP);
    setMaxAvatars(fitViewerAvatars(avail, viewers().length));
  };

  onMount(() => {
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(measure) : null;
    const barEl = p.bar();
    if (ro && barEl) ro.observe(barEl);
    if (ro && countBtn) ro.observe(countBtn);
    measure();
    onCleanup(() => ro?.disconnect());
  });

  createEffect(() => {
    void watch.mode;
    void watchingSelf();
    void viewers().length;
    void limit();
    const id = requestAnimationFrame(measure);
    onCleanup(() => cancelAnimationFrame(id));
  });

  createEffect(() => {
    void watch.mode;
    void watch.userId;
    setOpen(false);
  });

  const modalOpen = () => Boolean(ui.settings || viewer.open || pwPrompt.channelId);

  createEffect(() => {
    if (modalOpen()) {
      setOpen(false);
    }
  });

  createEffect(
    on(
      () => Boolean(p.volOpen?.()),
      (v, prev) => {
        if (v && !prev) setOpen(false);
      },
      { defer: true },
    ),
  );

  createEffect(
    on(
      () => viewers().length,
      (len, prev) => {
        if (open() && len === 0 && (prev ?? 0) > 0) {
          queueMicrotask(() => {
            if (open() && viewers().length === 0) pop?.focus();
          });
        }
      },
      { defer: true },
    ),
  );

  const updatePos = () => {
    if (!wrap) return;
    const r = wrap.getBoundingClientRect();
    setPos(
      placeViewerPop(
        { left: r.left, top: r.top, width: r.width },
        { width: window.innerWidth, height: window.innerHeight },
        228,
        8,
        8,
        280,
        titleTop(),
      ),
    );
  };

  const close = (refocus: boolean) => {
    setOpen(false);
    if (refocus) countBtn?.focus();
  };

  const onFocusOut = (e: FocusEvent) => {
    const target = e.relatedTarget as Node | null;
    if (target && !pop?.contains(target) && !wrap.contains(target)) close(false);
  };

  const toggle = () => {
    if (open()) {
      close(false);
      return;
    }
    if (modalOpen()) return;
    updatePos();
    setOpen(true);
  };

  createEffect(() => {
    if (!open()) return;
    updatePos();
    queueMicrotask(() => {
      updatePos();
      (viewers().length > 0 && list ? list : pop)?.focus();
    });
    const onDown = (e: PointerEvent) => {
      const target = e.target as Node | null;
      if (target && (pop?.contains(target) || wrap.contains(target))) return;
      close(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopPropagation();
      close(true);
    };
    document.addEventListener("pointerdown", onDown, true);
    document.addEventListener("keydown", onKey, true);
    window.addEventListener("resize", updatePos);
    onCleanup(() => {
      document.removeEventListener("pointerdown", onDown, true);
      document.removeEventListener("keydown", onKey, true);
      window.removeEventListener("resize", updatePos);
    });
  });

  const title = () => viewerTitleText(viewers().length, limit());

  return (
    <div ref={wrap} class="screen-viewers">
      <Show when={shown().length > 0}>
        <div class="screen-viewer-strip">
          <For each={shown()}>
            {(v) => (
              <button
                type="button"
                class="screen-viewer-ava"
                tabIndex={-1}
                data-tip={open() ? undefined : v.name}
                aria-label={v.name}
                onClick={toggle}
              >
                <Avatar user={{ id: v.id, name: v.name, avatar: v.avatar || undefined, online: false }} size={24} />
              </button>
            )}
          </For>
        </div>
      </Show>
      <button
        ref={countBtn}
        type="button"
        class={`screen-viewer-btn ${open() ? "open" : ""}`}
        data-tip="观众列表"
        aria-label="观众列表"
        aria-haspopup="dialog"
        aria-expanded={open()}
        onClick={toggle}
      >
        <Eye size={14} />
        <span class="screen-viewer-count">{viewerCountText(viewers().length, limit())}</span>
      </button>
      <Show when={open()}>
        <Portal>
          <div class="pop-anchor" style={{ left: `${pos().left}px`, bottom: `${pos().bottom}px` }}>
            <div
              ref={pop}
              class="screen-viewer-pop"
              role="dialog"
              tabIndex={-1}
              aria-label={title()}
              style={{ width: `${pos().width}px`, "max-height": `${pos().maxHeight}px` }}
              onFocusOut={onFocusOut}
            >
              <div class="screen-viewer-head">{title()}</div>
              <Show when={viewers().length > 0} fallback={<div class="screen-viewer-empty">暂无观众</div>}>
                <div ref={list} class="screen-viewer-list" tabIndex={0}>
                  <For each={viewers()}>
                    {(v) => (
                      <div class="screen-viewer-row">
                        <Avatar user={{ id: v.id, name: v.name, avatar: v.avatar || undefined, online: false }} size={24} />
                        <span class="screen-viewer-name">{v.name}</span>
                      </div>
                    )}
                  </For>
                </div>
              </Show>
            </div>
          </div>
        </Portal>
      </Show>
    </div>
  );
}
