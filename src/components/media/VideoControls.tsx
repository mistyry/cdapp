import { For, Show, createSignal, onCleanup, onMount } from "solid-js";
import ExternalLink from "lucide-solid/icons/external-link";
import Maximize from "lucide-solid/icons/maximize";
import Minimize from "lucide-solid/icons/minimize";
import Pause from "lucide-solid/icons/pause";
import Play from "lucide-solid/icons/play";
import RefreshCw from "lucide-solid/icons/refresh-cw";
import Volume1 from "lucide-solid/icons/volume-1";
import Volume2 from "lucide-solid/icons/volume-2";
import VolumeX from "lucide-solid/icons/volume-x";

export const VIDEO_RATES = [0.5, 0.75, 1, 1.25, 1.5, 2] as const;

export function formatVideoTime(sec: number): string {
  if (!Number.isFinite(sec) || sec < 0) return "0:00";
  const total = Math.floor(sec);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

function refocusRoot(el: HTMLElement | null) {
  el?.closest<HTMLElement>(".viewer-root")?.focus({ preventScroll: true });
}

export default function VideoControls(p: {
  playing: boolean;
  ended: boolean;
  currentTime: number;
  duration: number;
  buffered: number;
  rate: number;
  volume: number;
  expanded: boolean;
  onTogglePlay: () => void;
  onSeek: (time: number) => void;
  onSeekActive: (active: boolean) => void;
  onRate: (rate: number) => void;
  onToggleMute: () => void;
  onVolume: (vol: number) => void;
  onOpenExternal: () => void;
  onToggleExpanded: () => void;
}) {
  let seekEl: HTMLDivElement | undefined;
  let volEl: HTMLDivElement | undefined;
  let rateBoxEl: HTMLDivElement | undefined;
  let rateBtnEl: HTMLButtonElement | undefined;
  let rateMenuEl: HTMLDivElement | undefined;

  const [rateOpen, setRateOpen] = createSignal(false);
  const [seeking, setSeeking] = createSignal(false);
  const [volDragging, setVolDragging] = createSignal(false);
  const [hoverSeek, setHoverSeek] = createSignal<{ pct: number; time: number } | null>(null);

  const progressPct = () => (p.duration > 0 ? Math.max(0, Math.min(100, (p.currentTime / p.duration) * 100)) : 0);
  const bufferedPct = () => (p.duration > 0 ? Math.max(0, Math.min(100, (p.buffered / p.duration) * 100)) : 0);
  const playLabel = () => (p.ended ? "重新播放" : p.playing ? "暂停" : "播放");

  const rateItems = () => [...(rateMenuEl?.querySelectorAll<HTMLButtonElement>('[role="menuitemradio"]') ?? [])];

  const openRateMenu = (target: "active" | "first" | "last" = "active") => {
    setRateOpen(true);
    queueMicrotask(() => {
      const items = rateItems();
      if (!items.length) return;
      const el = target === "first"
        ? items[0]
        : target === "last"
          ? items[items.length - 1]
          : items.find((b) => b.getAttribute("aria-checked") === "true") ?? items[0];
      el?.focus({ preventScroll: true });
    });
  };

  const closeRateMenu = (refocusBtn: boolean) => {
    setRateOpen(false);
    if (refocusBtn) rateBtnEl?.focus({ preventScroll: true });
  };

  const ratioOf = (el: HTMLDivElement | undefined, clientX: number) => {
    if (!el) return 0;
    const r = el.getBoundingClientRect();
    return r.width > 0 ? Math.max(0, Math.min(1, (clientX - r.left) / r.width)) : 0;
  };

  const updateHover = (clientX: number) => {
    if (!(p.duration > 0)) return;
    const ratio = ratioOf(seekEl, clientX);
    setHoverSeek({ pct: ratio * 100, time: ratio * p.duration });
  };

  const onSeekDown = (e: PointerEvent) => {
    if (e.button !== 0 || !(p.duration > 0)) return;
    e.preventDefault();
    (e.currentTarget as HTMLDivElement).setPointerCapture(e.pointerId);
    setSeeking(true);
    p.onSeekActive(true);
    p.onSeek(ratioOf(seekEl, e.clientX) * p.duration);
    updateHover(e.clientX);
  };

  const onSeekMove = (e: PointerEvent) => {
    updateHover(e.clientX);
    if (seeking() && p.duration > 0) p.onSeek(ratioOf(seekEl, e.clientX) * p.duration);
  };

  const endSeek = (e: PointerEvent, canceled: boolean) => {
    if (!seeking()) return;
    setSeeking(false);
    p.onSeekActive(false);
    if ((e.currentTarget as HTMLDivElement).hasPointerCapture(e.pointerId)) {
      (e.currentTarget as HTMLDivElement).releasePointerCapture(e.pointerId);
    }
    if (canceled || !seekEl) {
      setHoverSeek(null);
      return;
    }
    const r = seekEl.getBoundingClientRect();
    if (e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom) {
      setHoverSeek(null);
    }
  };

  const onSeekKey = (e: KeyboardEvent) => {
    const step = { ArrowRight: 5, ArrowUp: 5, ArrowLeft: -5, ArrowDown: -5, PageUp: 15, PageDown: -15 }[e.key];
    let next: number | undefined;
    if (step !== undefined) next = p.currentTime + step;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = p.duration;
    if (next === undefined) return;
    e.preventDefault();
    e.stopPropagation();
    if (p.duration > 0) p.onSeek(next);
  };

  const onVolDown = (e: PointerEvent) => {
    if (e.button !== 0) return;
    e.preventDefault();
    (e.currentTarget as HTMLDivElement).setPointerCapture(e.pointerId);
    setVolDragging(true);
    p.onVolume(ratioOf(volEl, e.clientX));
  };

  const onVolMove = (e: PointerEvent) => {
    if (volDragging()) p.onVolume(ratioOf(volEl, e.clientX));
  };

  const onVolUp = (e: PointerEvent) => {
    if (!volDragging()) return;
    setVolDragging(false);
    if ((e.currentTarget as HTMLDivElement).hasPointerCapture(e.pointerId)) {
      (e.currentTarget as HTMLDivElement).releasePointerCapture(e.pointerId);
    }
  };

  const onVolKey = (e: KeyboardEvent) => {
    const step = { ArrowRight: 0.05, ArrowUp: 0.05, ArrowLeft: -0.05, ArrowDown: -0.05, PageUp: 0.2, PageDown: -0.2 }[e.key];
    let next: number | undefined;
    if (step !== undefined) next = p.volume + step;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = 1;
    if (next === undefined) return;
    e.preventDefault();
    e.stopPropagation();
    p.onVolume(next);
  };

  const onRateBtnKey = (e: KeyboardEvent) => {
    if (rateOpen()) return;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      e.preventDefault();
      e.stopPropagation();
      openRateMenu(e.key === "ArrowUp" ? "last" : "first");
    }
  };

  onMount(() => {
    const onDocDown = (e: PointerEvent) => {
      if (rateOpen() && rateBoxEl && !rateBoxEl.contains(e.target as Node)) setRateOpen(false);
    };
    const onWinKeyCapture = (e: KeyboardEvent) => {
      if (!rateOpen()) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        closeRateMenu(true);
        return;
      }
      if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
        e.preventDefault();
        e.stopPropagation();
        return;
      }
      if (e.key === "ArrowDown" || e.key === "ArrowUp" || e.key === "Home" || e.key === "End") {
        e.preventDefault();
        e.stopPropagation();
        const items = rateItems();
        if (!items.length) return;
        const i = items.indexOf(document.activeElement as HTMLButtonElement);
        const next = e.key === "Home"
          ? 0
          : e.key === "End"
            ? items.length - 1
            : e.key === "ArrowDown"
              ? (i + 1 + items.length) % items.length
              : (i - 1 + items.length) % items.length;
        items[next]?.focus({ preventScroll: true });
        return;
      }
      if (e.key === "Tab") {
        closeRateMenu(true);
      }
    };
    document.addEventListener("pointerdown", onDocDown, true);
    window.addEventListener("keydown", onWinKeyCapture, true);
    onCleanup(() => {
      document.removeEventListener("pointerdown", onDocDown, true);
      window.removeEventListener("keydown", onWinKeyCapture, true);
    });
  });

  return (
    <div class="viewer-controls">
      <div
        ref={seekEl}
        class={`viewer-seek ${seeking() ? "dragging" : ""}`}
        role="slider"
        tabIndex={0}
        aria-label="播放进度"
        aria-valuemin={0}
        aria-valuemax={Math.round(p.duration)}
        aria-valuenow={Math.round(p.currentTime)}
        aria-valuetext={formatVideoTime(p.currentTime)}
        onPointerDown={onSeekDown}
        onPointerMove={onSeekMove}
        onPointerUp={(e) => endSeek(e, false)}
        onPointerCancel={(e) => endSeek(e, true)}
        onPointerLeave={() => !seeking() && setHoverSeek(null)}
        onKeyDown={onSeekKey}
      >
        <div class="viewer-seek-rail" />
        <div class="viewer-seek-buf" style={{ width: `${bufferedPct()}%` }} />
        <div class="viewer-seek-fill" style={{ width: `${progressPct()}%` }} />
        <div class="viewer-seek-knob" style={{ left: `${progressPct()}%` }} />
        <Show when={hoverSeek()}>
          {(h) => <div class="viewer-seek-tip" style={{ left: `${h().pct}%` }}>{formatVideoTime(h().time)}</div>}
        </Show>
      </div>
      <div class="viewer-ctrl-row">
        <button
          type="button"
          class="viewer-ctrl-btn viewer-video-playbtn"
          aria-label={playLabel()}
          data-tip={playLabel()}
          onClick={(e) => {
            p.onTogglePlay();
            if (e.detail > 0) refocusRoot(e.currentTarget);
          }}
        >
          <Show when={p.ended} fallback={
            <Show when={p.playing} fallback={<Play size={18} fill="currentColor" />}>
              <Pause size={18} fill="currentColor" />
            </Show>
          }>
            <RefreshCw size={17} />
          </Show>
        </button>
        <span class="viewer-time">
          {formatVideoTime(p.currentTime)} / {p.duration > 0 ? formatVideoTime(p.duration) : "--:--"}
        </span>
        <div class="viewer-ctrl-spacer" />
        <div class="viewer-rate-box" ref={rateBoxEl}>
          <button
            ref={rateBtnEl}
            type="button"
            class="viewer-rate-btn"
            aria-label="播放倍速"
            data-tip="播放倍速"
            aria-haspopup="menu"
            aria-expanded={rateOpen()}
            onKeyDown={onRateBtnKey}
            onClick={(e) => {
              if (rateOpen()) {
                closeRateMenu(e.detail === 0);
                if (e.detail > 0) refocusRoot(e.currentTarget);
              } else {
                openRateMenu("active");
              }
            }}
          >
            {`${p.rate}x`}
          </button>
          <Show when={rateOpen()}>
            <div ref={rateMenuEl} class="viewer-rate-menu" role="menu" aria-label="倍速选项">
              <For each={VIDEO_RATES}>
                {(r) => (
                  <button
                    type="button"
                    class={`viewer-rate-opt ${p.rate === r ? "active" : ""}`}
                    role="menuitemradio"
                    aria-checked={p.rate === r}
                    onClick={(e) => {
                      p.onRate(r);
                      if (e.detail > 0) {
                        closeRateMenu(false);
                        refocusRoot(rateBtnEl ?? null);
                      } else {
                        closeRateMenu(true);
                      }
                    }}
                  >
                    {`${r}x`}
                  </button>
                )}
              </For>
            </div>
          </Show>
        </div>
        <div class="viewer-vol-box">
          <button
            type="button"
            class="viewer-ctrl-btn"
            aria-label={p.volume === 0 ? "取消静音" : "静音"}
            data-tip={p.volume === 0 ? "取消静音" : "静音"}
            onClick={(e) => {
              p.onToggleMute();
              if (e.detail > 0) refocusRoot(e.currentTarget);
            }}
          >
            <Show when={p.volume > 0} fallback={<VolumeX size={18} />}>
              <Show when={p.volume >= 0.5} fallback={<Volume1 size={18} />}>
                <Volume2 size={18} />
              </Show>
            </Show>
          </button>
          <div
            ref={volEl}
            class={`viewer-vol-track ${volDragging() ? "dragging" : ""}`}
            role="slider"
            tabIndex={0}
            aria-label="音量"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(p.volume * 100)}
            aria-valuetext={`${Math.round(p.volume * 100)}%`}
            onPointerDown={onVolDown}
            onPointerMove={onVolMove}
            onPointerUp={onVolUp}
            onPointerCancel={onVolUp}
            onKeyDown={onVolKey}
          >
            <div class="viewer-vol-rail" />
            <div class="viewer-vol-fill" style={{ width: `${p.volume * 100}%` }} />
            <div class="viewer-vol-knob" style={{ left: `${p.volume * 100}%` }} />
          </div>
        </div>
        <button
          type="button"
          class="viewer-ctrl-btn"
          aria-label="在浏览器打开"
          data-tip="在浏览器打开"
          onClick={(e) => {
            p.onOpenExternal();
            if (e.detail > 0) refocusRoot(e.currentTarget);
          }}
        >
          <ExternalLink size={17} />
        </button>
        <button
          type="button"
          class="viewer-ctrl-btn"
          aria-label={p.expanded ? "退出铺满" : "铺满窗口"}
          data-tip={p.expanded ? "退出铺满" : "铺满窗口"}
          onClick={(e) => {
            p.onToggleExpanded();
            if (e.detail > 0) refocusRoot(e.currentTarget);
          }}
        >
          <Show when={p.expanded} fallback={<Maximize size={17} />}>
            <Minimize size={17} />
          </Show>
        </button>
      </div>
    </div>
  );
}
