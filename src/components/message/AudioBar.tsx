import { Show, createEffect, createSignal, on, onCleanup } from "solid-js";
import ExternalLink from "lucide-solid/icons/external-link";
import Pause from "lucide-solid/icons/pause";
import Play from "lucide-solid/icons/play";
import Volume2 from "lucide-solid/icons/volume-2";
import VolumeX from "lucide-solid/icons/volume-x";
import { durationText, formatAudioTimes, safeHttpsUrl, sizeText } from "../../lib/content";
import { safeUrl } from "../../lib/kmarkdown";
import { claimActiveAudio, releaseActiveAudio } from "../../stores/mediaViewer";
import { open } from "./Kmd";

const RATES = [1, 1.25, 1.5, 2, 0.75] as const;
let audioSeq = 0;

export default function AudioBar(p: {
  url?: string | null;
  linkUrl?: string | null;
  name?: string;
  size?: number;
  duration?: number;
  compact?: boolean;
}) {
  const id = `audio-${++audioSeq}`;
  let audioEl: HTMLAudioElement | undefined;
  let trackEl: HTMLDivElement | undefined;
  let pendingSeek: number | null = null;

  const [failed, setFailed] = createSignal(false);
  const [playing, setPlaying] = createSignal(false);
  const [ended, setEnded] = createSignal(false);
  const [currentTime, setCurrentTime] = createSignal(0);
  const [metaDuration, setMetaDuration] = createSignal<number | undefined>(undefined);
  const [buffered, setBuffered] = createSignal(0);
  const [muted, setMuted] = createSignal(false);
  const [rateIdx, setRateIdx] = createSignal(0);
  const [dragging, setDragging] = createSignal(false);

  const playUrl = () => safeHttpsUrl(p.url);
  const extUrl = () => {
    const raw = p.linkUrl ?? p.url;
    return raw ? safeUrl(raw) : null;
  };
  const totalSec = () => metaDuration() ?? (p.duration && p.duration > 0 ? p.duration : 0);
  const times = () => formatAudioTimes(currentTime(), totalSec(), ended());
  const rate = () => RATES[rateIdx()] ?? 1;
  const pct = () => {
    const d = totalSec();
    return d > 0 ? Math.max(0, Math.min(100, (currentTime() / d) * 100)) : 0;
  };
  const bufPct = () => {
    const d = totalSec();
    return d > 0 ? Math.max(0, Math.min(100, (buffered() / d) * 100)) : 0;
  };

  createEffect(on(() => p.url, () => {
    releaseActiveAudio(id);
    pendingSeek = null;
    if (audioEl) audioEl.pause();
    setFailed(false);
    setPlaying(false);
    setEnded(false);
    setCurrentTime(0);
    setMetaDuration(undefined);
    setBuffered(0);
    setRateIdx(0);
    setMuted(false);
  }, { defer: true }));

  onCleanup(() => {
    releaseActiveAudio(id);
    if (audioEl) {
      audioEl.pause();
      audioEl.removeAttribute("src");
      audioEl.load();
    }
  });

  const syncBuffered = () => {
    if (!audioEl || !audioEl.buffered.length) return;
    setBuffered(audioEl.buffered.end(audioEl.buffered.length - 1));
  };

  const applyPendingSeek = (el: HTMLAudioElement) => {
    if (pendingSeek === null || !Number.isFinite(el.duration) || !(el.duration > 0)) return;
    const target = Math.max(0, Math.min(el.duration, pendingSeek));
    pendingSeek = null;
    el.currentTime = target;
    setCurrentTime(target);
  };

  const seekTo = (t: number) => {
    const d = totalSec();
    if (!(d > 0)) return;
    const clamped = Math.max(0, Math.min(d, t));
    setCurrentTime(clamped);
    if (clamped < d - 0.05) setEnded(false);
    if (audioEl && Number.isFinite(audioEl.duration) && audioEl.duration > 0) {
      pendingSeek = null;
      audioEl.currentTime = Math.max(0, Math.min(audioEl.duration, clamped));
    } else {
      pendingSeek = clamped;
    }
  };

  const togglePlay = () => {
    if (!audioEl) return;
    if (audioEl.paused) {
      const d = totalSec();
      if (ended() || audioEl.ended || (d > 0 && currentTime() >= d - 0.05)) {
        audioEl.currentTime = 0;
        setCurrentTime(0);
        setEnded(false);
      }
      audioEl.defaultPlaybackRate = rate();
      audioEl.playbackRate = rate();
      audioEl.muted = muted();
      claimActiveAudio(id, () => audioEl?.pause());
      void audioEl.play().catch(() => {
        releaseActiveAudio(id);
        setPlaying(false);
      });
    } else {
      audioEl.pause();
    }
  };

  const cycleRate = () => {
    const next = (rateIdx() + 1) % RATES.length;
    setRateIdx(next);
    if (audioEl) {
      audioEl.defaultPlaybackRate = RATES[next];
      audioEl.playbackRate = RATES[next];
    }
  };

  const toggleMute = () => {
    const next = !muted();
    setMuted(next);
    if (audioEl) audioEl.muted = next;
  };

  const seekByClientX = (clientX: number) => {
    if (!trackEl) return;
    const d = totalSec();
    if (!(d > 0)) return;
    const r = trackEl.getBoundingClientRect();
    const ratio = r.width > 0 ? Math.max(0, Math.min(1, (clientX - r.left) / r.width)) : 0;
    seekTo(ratio * d);
  };

  const onTrackDown = (e: PointerEvent) => {
    if (e.button !== 0) return;
    e.preventDefault();
    (e.currentTarget as HTMLDivElement).setPointerCapture(e.pointerId);
    setDragging(true);
    seekByClientX(e.clientX);
  };

  const onTrackMove = (e: PointerEvent) => {
    if (!dragging()) return;
    seekByClientX(e.clientX);
  };

  const onTrackUp = (e: PointerEvent) => {
    if (!dragging()) return;
    setDragging(false);
    if ((e.currentTarget as HTMLDivElement).hasPointerCapture(e.pointerId)) {
      (e.currentTarget as HTMLDivElement).releasePointerCapture(e.pointerId);
    }
  };

  const onTrackKey = (e: KeyboardEvent) => {
    const d = totalSec();
    const step = { ArrowRight: 5, ArrowUp: 5, ArrowLeft: -5, ArrowDown: -5, PageUp: 15, PageDown: -15 }[e.key];
    let next: number | undefined;
    if (step !== undefined) next = currentTime() + step;
    else if (e.key === "Home") next = 0;
    else if (e.key === "End") next = d;
    if (next === undefined) return;
    e.preventDefault();
    e.stopPropagation();
    if (d > 0) seekTo(next);
  };

  const fallbackDur = () => {
    const d = totalSec();
    return d > 0 ? durationText(d) : "";
  };

  const rateBtn = () => (
    <button
      type="button"
      class="audio-rate-btn"
      aria-label="切换倍速"
      data-tip="切换倍速"
      onClick={cycleRate}
    >
      {`${rate()}x`}
    </button>
  );

  const muteBtn = () => (
    <button
      type="button"
      class="audio-icon-btn"
      aria-label={muted() ? "取消静音" : "静音"}
      data-tip={muted() ? "取消静音" : "静音"}
      onClick={toggleMute}
    >
      <Show when={muted()} fallback={<Volume2 size={15} />}>
        <VolumeX size={15} />
      </Show>
    </button>
  );

  return (
    <Show
      when={playUrl() && !failed()}
      fallback={
        <Show
          when={!p.compact}
          fallback={
            <Show when={extUrl()}>
              {(u) => <a class="card-btn card-btn-primary" href={u()} rel="noopener noreferrer" target="_blank" onClick={(e) => open(e, u())}>打开音频</a>}
            </Show>
          }
        >
          <div class="msg-file">
            {"[语音] "}
            <Show when={extUrl()} fallback={<span>{p.name || "音频"}</span>}>
              {(u) => <a class="link" href={u()} rel="noopener noreferrer" target="_blank" onClick={(e) => open(e, u())}>{p.name || "打开音频"}</a>}
            </Show>
            <Show when={fallbackDur()}><span class="size">{fallbackDur()}</span></Show>
            <Show when={p.size}><span class="size">{sizeText(p.size!)}</span></Show>
          </div>
        </Show>
      }
    >
      <div class={`audio-bar ${p.compact ? "compact" : ""}`}>
        <audio
          ref={audioEl}
          class="audio-native"
          preload="metadata"
          src={playUrl()!}
          onLoadedMetadata={(e) => {
            const el = e.currentTarget;
            const d = el.duration;
            if (Number.isFinite(d) && d > 0) setMetaDuration(d);
            applyPendingSeek(el);
            el.defaultPlaybackRate = rate();
            el.playbackRate = rate();
            el.muted = muted();
            syncBuffered();
          }}
          onDurationChange={(e) => {
            const el = e.currentTarget;
            const d = el.duration;
            if (Number.isFinite(d) && d > 0) {
              setMetaDuration(d);
              applyPendingSeek(el);
            }
          }}
          onTimeUpdate={(e) => {
            if (!dragging()) setCurrentTime(e.currentTarget.currentTime);
          }}
          onProgress={syncBuffered}
          onPlay={() => {
            if (audioEl) {
              audioEl.defaultPlaybackRate = rate();
              audioEl.playbackRate = rate();
            }
            setEnded(false);
            setPlaying(true);
          }}
          onPause={() => {
            setPlaying(false);
            releaseActiveAudio(id);
          }}
          onEnded={() => {
            const d = totalSec();
            if (d > 0) setCurrentTime(d);
            setEnded(true);
            setPlaying(false);
            releaseActiveAudio(id);
          }}
          onError={() => {
            releaseActiveAudio(id);
            setPlaying(false);
            setFailed(true);
          }}
        />
        <div class="audio-bar-row">
          <button
            type="button"
            class="audio-play-btn"
            aria-label={playing() ? "暂停" : "播放"}
            data-tip={playing() ? "暂停" : "播放"}
            onClick={togglePlay}
          >
            <Show when={playing()} fallback={<Play size={14} fill="currentColor" />}>
              <Pause size={14} fill="currentColor" />
            </Show>
          </button>
          <div
            ref={trackEl}
            class={`audio-track ${dragging() ? "dragging" : ""}`}
            role="slider"
            tabIndex={0}
            aria-label="播放进度"
            aria-valuemin={0}
            aria-valuemax={totalSec() > 0 ? Math.max(1, Math.round(totalSec())) : 0}
            aria-valuenow={
              totalSec() > 0 && (ended() || (currentTime() > 0 && currentTime() >= totalSec() - 0.05))
                ? Math.max(1, Math.round(totalSec()))
                : Math.round(currentTime())
            }
            aria-valuetext={times().current}
            onPointerDown={onTrackDown}
            onPointerMove={onTrackMove}
            onPointerUp={onTrackUp}
            onPointerCancel={onTrackUp}
            onKeyDown={onTrackKey}
          >
            <div class="audio-rail" />
            <div class="audio-buf" style={{ width: `${bufPct()}%` }} />
            <div class="audio-fill" style={{ width: `${pct()}%` }} />
            <div class="audio-knob" style={{ left: `${pct()}%` }} />
          </div>
          <span class="audio-time">
            {`${times().current} / ${times().total}`}
          </span>
          <Show when={!p.compact}>
            {rateBtn()}
            {muteBtn()}
          </Show>
        </div>
        <Show when={p.compact}>
          <div class="audio-bar-foot">
            {rateBtn()}
            {muteBtn()}
            <div class="audio-bar-spacer" />
            <Show when={extUrl()}>
              {(u) => (
                <a
                  class="audio-icon-btn"
                  href={u()}
                  rel="noopener noreferrer"
                  target="_blank"
                  aria-label="在浏览器打开"
                  data-tip="在浏览器打开"
                  onClick={(e) => open(e, u())}
                >
                  <ExternalLink size={14} />
                </a>
              )}
            </Show>
          </div>
        </Show>
        <Show when={!p.compact && (p.name || p.size || extUrl())}>
          <div class="msg-media-meta">
            <Show when={p.name}><span class="msg-media-name">{p.name}</span></Show>
            <Show when={p.size}><span class="size">{sizeText(p.size!)}</span></Show>
            <Show when={extUrl()}>
              {(u) => <a class="link" href={u()} rel="noopener noreferrer" target="_blank" onClick={(e) => open(e, u())}>打开音频</a>}
            </Show>
          </div>
        </Show>
      </div>
    </Show>
  );
}
