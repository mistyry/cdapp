import { Show, createEffect, createSignal, on, onCleanup, onMount } from "solid-js";
import Play from "lucide-solid/icons/play";
import RefreshCw from "lucide-solid/icons/refresh-cw";
import { openUrl } from "@tauri-apps/plugin-opener";
import { computeVideoShellSize } from "../../lib/viewerGeom";
import type { ViewerItem } from "../../stores/mediaViewer";
import VideoControls from "./VideoControls";

function openExternal(url: string) {
  openUrl(url).catch(() => window.open(url, "_blank", "noopener,noreferrer"));
}

export default function VideoViewer(p: {
  item: ViewerItem;
  itemKey: string;
  onMeta: (size: { width: number; height: number } | null) => void;
  onBackdropClick: () => void;
}) {
  let stageEl: HTMLDivElement | undefined;
  let videoEl: HTMLVideoElement | undefined;
  let backdropDown = false;
  let lastVolume = 1;
  let playSeq = 0;
  let loadedSrc = "";
  let resettingSource = false;
  let pendingSeek: number | null = null;

  const [stageSize, setStageSize] = createSignal({ w: window.innerWidth, h: window.innerHeight });
  const [playing, setPlaying] = createSignal(false);
  const [ended, setEnded] = createSignal(false);
  const [buffering, setBuffering] = createSignal(true);
  const [failed, setFailed] = createSignal(false);
  const [currentTime, setCurrentTime] = createSignal(0);
  const [duration, setDuration] = createSignal(0);
  const [buffered, setBuffered] = createSignal(0);
  const [rate, setRate] = createSignal<number>(1);
  const [muted, setMuted] = createSignal(false);
  const [volume, setVolume] = createSignal(1);
  const [expanded, setExpanded] = createSignal(false);
  const [seeking, setSeeking] = createSignal(false);
  const [videoDims, setVideoDims] = createSignal<{ w: number; h: number } | null>(
    p.item.width && p.item.height ? { w: p.item.width, h: p.item.height } : null,
  );

  const totalSec = () => (duration() > 0 ? duration() : p.item.duration ?? 0);
  const effectiveVolume = () => (muted() ? 0 : volume());
  const shellMetrics = () => {
    const d = videoDims();
    const s = stageSize();
    return computeVideoShellSize(d?.w ?? 0, d?.h ?? 0, s.w, s.h);
  };

  const stopVideo = (el?: HTMLVideoElement) => {
    if (!el) return;
    el.pause();
    el.removeAttribute("src");
    el.load();
  };

  const syncBuffered = () => {
    if (!videoEl || !videoEl.buffered.length) return;
    setBuffered(videoEl.buffered.end(videoEl.buffered.length - 1));
  };

  const applyPendingSeek = (v: HTMLVideoElement) => {
    if (pendingSeek === null || !Number.isFinite(v.duration) || !(v.duration > 0)) return;
    const target = Math.max(0, Math.min(v.duration, pendingSeek));
    pendingSeek = null;
    v.currentTime = target;
    setCurrentTime(target);
    if (target < v.duration) setEnded(false);
  };

  const applyRate = (next: number) => {
    setRate(next);
    if (videoEl) {
      videoEl.defaultPlaybackRate = next;
      videoEl.playbackRate = next;
    }
  };

  const applyVolume = (next: number) => {
    const clamped = Math.max(0, Math.min(1, Math.round(next * 100) / 100));
    setVolume(clamped);
    if (clamped > 0) {
      lastVolume = clamped;
      setMuted(false);
    } else {
      setMuted(true);
    }
    if (videoEl) {
      videoEl.volume = clamped;
      videoEl.muted = clamped === 0;
    }
  };

  const toggleMute = () => {
    if (muted() || volume() === 0) {
      const restore = lastVolume > 0 ? lastVolume : 0.8;
      setMuted(false);
      setVolume(restore);
      if (videoEl) {
        videoEl.muted = false;
        videoEl.volume = restore;
      }
    } else {
      lastVolume = volume();
      setMuted(true);
      if (videoEl) videoEl.muted = true;
    }
  };

  const seekTo = (t: number) => {
    const d = totalSec();
    if (!(d > 0)) return;
    const clamped = Math.max(0, Math.min(d, t));
    setCurrentTime(clamped);
    if (clamped < d) setEnded(false);
    if (videoEl && Number.isFinite(videoEl.duration) && videoEl.duration > 0) {
      pendingSeek = null;
      videoEl.currentTime = Math.max(0, Math.min(videoEl.duration, clamped));
    } else {
      pendingSeek = clamped;
    }
  };

  const togglePlay = () => {
    if (!videoEl || failed()) return;
    const el = videoEl;
    const seq = playSeq;
    const desired = rate();
    if (ended() || el.ended || (el.paused && totalSec() > 0 && currentTime() >= totalSec() - 0.1)) {
      el.currentTime = 0;
      setCurrentTime(0);
      setEnded(false);
      el.defaultPlaybackRate = desired;
      el.playbackRate = desired;
      void el.play().catch(() => {
        if (seq !== playSeq || videoEl !== el) return;
        setPlaying(!el.paused);
        setBuffering(false);
      });
      return;
    }
    if (el.paused) {
      el.defaultPlaybackRate = desired;
      el.playbackRate = desired;
      void el.play().catch(() => {
        if (seq !== playSeq || videoEl !== el) return;
        setPlaying(!el.paused);
        setBuffering(false);
      });
    } else {
      el.pause();
    }
  };

  createEffect(on(() => p.itemKey, () => {
    const seq = ++playSeq;
    const expectedSrc = p.item.src;
    const sameLoaded = loadedSrc === expectedSrc && Boolean(videoEl?.isConnected);
    loadedSrc = expectedSrc;
    const desired = rate();
    resettingSource = !sameLoaded;
    pendingSeek = null;
    setPlaying(false);
    setEnded(false);
    setBuffering(true);
    setFailed(false);
    setCurrentTime(0);
    setDuration(p.item.duration ?? 0);
    setBuffered(0);
    setVideoDims(p.item.width && p.item.height ? { w: p.item.width, h: p.item.height } : null);
    p.onMeta(null);
    if (videoEl?.isConnected) {
      videoEl.defaultPlaybackRate = desired;
      videoEl.playbackRate = desired;
    }
    queueMicrotask(() => {
      const el = videoEl;
      if (seq !== playSeq || !el) return;
      el.defaultPlaybackRate = rate();
      el.playbackRate = rate();
      el.volume = volume();
      el.muted = muted();
      if (el.getAttribute("src") === expectedSrc) {
        if (sameLoaded) el.pause();
        if (el.readyState >= 1) {
          el.currentTime = 0;
          if (Number.isFinite(el.duration) && el.duration > 0) setDuration(el.duration);
          if (el.videoWidth > 0 && el.videoHeight > 0) {
            setVideoDims({ w: el.videoWidth, h: el.videoHeight });
            p.onMeta({ width: el.videoWidth, height: el.videoHeight });
          }
          syncBuffered();
          if (el.readyState >= 3) {
            setBuffering(false);
            resettingSource = false;
          }
        }
      }
      void el.play().then(() => {
        if (seq !== playSeq || videoEl !== el) return;
        setPlaying(!el.paused);
        setBuffering(el.readyState < 3);
        resettingSource = false;
      }).catch(() => {
        if (seq !== playSeq || videoEl !== el) return;
        setPlaying(!el.paused);
        setBuffering(false);
        resettingSource = false;
      });
    });
  }));

  onCleanup(() => {
    playSeq++;
    stopVideo(videoEl);
  });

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
      if (e.key === " " || e.code === "Space") {
        const target = e.target as HTMLElement | null;
        if (target?.closest('[role="menuitemradio"]')) return;
        if (
          document.documentElement.hasAttribute("data-keyboard")
          && target?.closest(".media-viewer button, .media-viewer a")
          && !target.closest(".viewer-video-playbtn")
        ) return;
        e.preventDefault();
        togglePlay();
      } else if (e.key === "k" || e.key === "K") {
        e.preventDefault();
        togglePlay();
      } else if (e.key === "ArrowLeft") {
        e.preventDefault();
        seekTo(currentTime() - 5);
      } else if (e.key === "ArrowRight") {
        e.preventDefault();
        seekTo(currentTime() + 5);
      } else if (e.key === "m" || e.key === "M") {
        e.preventDefault();
        toggleMute();
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        applyVolume(effectiveVolume() + 0.1);
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        applyVolume(effectiveVolume() - 0.1);
      }
    };
    window.addEventListener("keydown", onKey);
    onCleanup(() => {
      ro.disconnect();
      window.removeEventListener("keydown", onKey);
    });
  });

  const extUrl = () => p.item.linkUrl ?? p.item.src;

  return (
    <div
      ref={stageEl}
      class={`viewer-stage viewer-video-stage ${expanded() ? "expanded" : ""}`}
      onPointerDown={(e) => { backdropDown = e.target === stageEl; }}
      onClick={(e) => {
        if (backdropDown && e.target === stageEl) p.onBackdropClick();
        backdropDown = false;
      }}
    >
      <Show
        when={!failed()}
        fallback={
          <div class="viewer-error" onClick={(e) => e.stopPropagation()}>
            <p>视频无法播放</p>
            <button type="button" class="viewer-error-btn" onClick={() => openExternal(extUrl())}>
              在浏览器打开
            </button>
          </div>
        }
      >
        <div
          class={`viewer-video-shell ${expanded() ? "expanded" : ""}`}
          style={!expanded() ? { width: `${shellMetrics().width}px` } : undefined}
          onClick={(e) => e.stopPropagation()}
        >
          <div
            class="viewer-video-surface"
            style={!expanded()
              ? {
                  "aspect-ratio": videoDims() ? `${videoDims()!.w} / ${videoDims()!.h}` : "16 / 9",
                  "max-height": `${shellMetrics().maxSurfaceHeight}px`,
                }
              : undefined}
            onClick={togglePlay}
            onDblClick={(e) => {
              e.stopPropagation();
              setExpanded((v) => !v);
            }}
          >
            <video
              ref={videoEl}
              class="viewer-video"
              preload="auto"
              playsinline
              src={p.item.src}
              poster={p.item.poster ?? undefined}
              onLoadedMetadata={(e) => {
                const v = e.currentTarget;
                if (Number.isFinite(v.duration) && v.duration > 0) setDuration(v.duration);
                applyPendingSeek(v);
                if (v.videoWidth > 0 && v.videoHeight > 0) {
                  setVideoDims({ w: v.videoWidth, h: v.videoHeight });
                  p.onMeta({ width: v.videoWidth, height: v.videoHeight });
                }
                v.defaultPlaybackRate = rate();
                v.playbackRate = rate();
                v.volume = volume();
                v.muted = muted();
                resettingSource = false;
                syncBuffered();
              }}
              onCanPlay={() => {
                resettingSource = false;
                setBuffering(false);
              }}
              onWaiting={() => setBuffering(true)}
              onPlaying={() => {
                resettingSource = false;
                setBuffering(false);
                setPlaying(true);
                setEnded(false);
              }}
              onPlay={(e) => {
                const v = e.currentTarget;
                v.defaultPlaybackRate = rate();
                v.playbackRate = rate();
                setPlaying(!v.paused);
                if (!v.paused) setEnded(false);
              }}
              onPause={(e) => setPlaying(!e.currentTarget.paused)}
              onEnded={() => {
                setPlaying(false);
                setEnded(true);
                setBuffering(false);
              }}
              onTimeUpdate={(e) => {
                if (!seeking()) setCurrentTime(e.currentTarget.currentTime);
              }}
              onDurationChange={(e) => {
                const v = e.currentTarget;
                if (Number.isFinite(v.duration) && v.duration > 0) {
                  setDuration(v.duration);
                  applyPendingSeek(v);
                }
              }}
              onProgress={syncBuffered}
              onRateChange={(e) => {
                const v = e.currentTarget;
                if (resettingSource) {
                  const desired = rate();
                  if (Math.abs(v.playbackRate - desired) > 0.001) {
                    v.defaultPlaybackRate = desired;
                    v.playbackRate = desired;
                  }
                  return;
                }
                const r = v.playbackRate;
                if (Number.isFinite(r) && r > 0) setRate(r);
              }}
              onError={(e) => {
                if (e.currentTarget.getAttribute("src") !== p.item.src) return;
                resettingSource = false;
                setBuffering(false);
                setPlaying(false);
                setFailed(true);
              }}
            />
            <Show when={buffering()}>
              <div class="viewer-spinner" role="status" aria-label="缓冲中" />
            </Show>
            <Show when={!playing() && !buffering()}>
              <div class="viewer-video-center-play" aria-hidden="true">
                <Show when={ended()} fallback={<Play size={30} fill="currentColor" />}>
                  <RefreshCw size={28} />
                </Show>
              </div>
            </Show>
          </div>
          <VideoControls
            playing={playing()}
            ended={ended()}
            currentTime={currentTime()}
            duration={totalSec()}
            buffered={buffered()}
            rate={rate()}
            volume={effectiveVolume()}
            expanded={expanded()}
            onTogglePlay={togglePlay}
            onSeek={seekTo}
            onSeekActive={setSeeking}
            onRate={applyRate}
            onToggleMute={toggleMute}
            onVolume={applyVolume}
            onOpenExternal={() => openExternal(extUrl())}
            onToggleExpanded={() => setExpanded((v) => !v)}
          />
        </div>
      </Show>
    </div>
  );
}
