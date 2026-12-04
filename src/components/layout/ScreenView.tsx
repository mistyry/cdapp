import { Show, createEffect, createMemo, createSignal, on, onCleanup, onMount } from "solid-js";
import ArrowLeft from "lucide-solid/icons/arrow-left";
import Fullscreen from "lucide-solid/icons/fullscreen";
import Headphones from "lucide-solid/icons/headphones";
import Maximize from "lucide-solid/icons/maximize";
import Mic from "lucide-solid/icons/mic";
import Minimize from "lucide-solid/icons/minimize";
import PictureInPicture2 from "lucide-solid/icons/picture-in-picture-2";
import RotateCw from "lucide-solid/icons/rotate-cw";
import Shrink from "lucide-solid/icons/shrink";
import Volume2 from "lucide-solid/icons/volume-2";
import X from "lucide-solid/icons/x";
import { attachCanvas, detachCanvas, refreshBusy, refreshWatch, setShareVolume, setWatchMode, stopWatch, toggleShareMute, watch, watchingSelf } from "../../stores/watch";
import { SHARE_VOLUME_MAX, mic, micFailed, output, shareVolumeOf, toggleDeafen, toggleMic, voice } from "../../stores/voice";
import { HeadphoneOffIcon, MicOffIcon, SpeakerOffMark } from "../common/icons";
import { IDLE_MS, idleTimer } from "../../lib/idle";
import { HoverVolume, setVolumeOf, volumeOf } from "./AudioPanel";
import ScreenViewers from "./ScreenViewers";

export function SharePaused(p: { name: string }) {
  return (
    <div class="screen-paused" role="status" aria-label="屏幕共享已暂停">
      <div class="screen-paused-title">屏幕共享已暂停</div>
      <div class="screen-paused-sub">{p.name} 将自己的程序窗口最小化了</div>
    </div>
  );
}

export default function ScreenView() {
  let canvas!: HTMLCanvasElement;
  let root!: HTMLDivElement;
  let bar!: HTMLDivElement;
  onMount(() => attachCanvas(canvas));
  onCleanup(() => detachCanvas(canvas));
  const [openVols, setOpenVols] = createSignal<Record<string, boolean>>({});
  const setVol = (k: string) => (on: boolean) =>
    setOpenVols((prev) => (Boolean(prev[k]) === on ? prev : { ...prev, [k]: on }));
  const [viewersOpen, setViewersOpen] = createSignal(false);
  const anyVolOpen = createMemo(() => Object.values(openVols()).some(Boolean));
  const held = () => viewersOpen() || anyVolOpen();
  const [over, setOver] = createSignal(false);
  const [idle, setIdle] = createSignal(false);
  const name = () => {
    if (watchingSelf()) return voice.me?.name || "我";
    const p = voice.peers.find((x) => x.id === watch.userId);
    return p?.name || "未知用户";
  };
  const expanded = () => watch.mode === "app" || watch.mode === "screen";
  const muted = () => shareVolumeOf(watch.userId) === 0;
  const busy = () => held() || over() || root.querySelector(".screen-ctrls:focus-visible, .screen-ctrls :focus-visible") !== null;
  const timer = idleTimer(IDLE_MS, setIdle, busy);
  onCleanup(() => timer.stop());
  createEffect(() => (expanded() ? timer.poke() : timer.stop()));
  const poke = () => expanded() && timer.poke();
  createEffect(on(held, () => poke(), { defer: true }));
  const ctrlHover = { onPointerEnter: () => setOver(true), onPointerLeave: () => setOver(false) };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape" && expanded()) {
      if (e.defaultPrevented || viewersOpen()) return;
      e.preventDefault();
      void setWatchMode("stage");
      return;
    }
    poke();
  };
  onMount(() => window.addEventListener("keydown", onKey));
  onCleanup(() => window.removeEventListener("keydown", onKey));
  return (
    <div
      ref={root}
      class={`screen-view ${expanded() ? "expanded" : ""}`}
      classList={{ idle: expanded() && idle(), awake: expanded() && !idle() }}
      aria-label={`${name()} 的屏幕共享`}
      onPointerMove={poke}
      onPointerDown={poke}
      onWheel={poke}
    >
      <canvas ref={canvas} class="screen-canvas" />
      <Show when={watch.paused} fallback={
        <Show when={watch.phase !== "playing"}>
          <div class="screen-wait" role="status" aria-label="正在连接" />
        </Show>
      }>
        <SharePaused name={name()} />
      </Show>
      <Show when={watch.mode === "stage"}>
        <button class="screen-btn screen-back" data-tip="返回列表" aria-label="返回列表" disabled={!watch.generation} onClick={() => void setWatchMode("kept")}>
          <ArrowLeft size={18} />
        </button>
      </Show>
      <Show when={expanded()}>
        <button class="screen-btn screen-back screen-ctrls" data-tip="返回" aria-label="返回" {...ctrlHover} onClick={() => void setWatchMode("stage")}>
          <ArrowLeft size={18} />
        </button>
      </Show>
      <div ref={bar} class={`screen-bar screen-ctrls ${held() ? "held" : ""}`} {...ctrlHover}>
        <Show when={expanded()}>
          <HoverVolume label="麦克风音量" value={() => volumeOf("input")} set={(v) => setVolumeOf("input", v)} onOpen={setVol("input")}>
            <button class="screen-btn" aria-busy={mic.busy} aria-pressed={mic.muted} aria-label={mic.muted ? "取消静音" : "静音"} onClick={() => !mic.busy && void toggleMic()}>
              {mic.muted || micFailed() ? <MicOffIcon size={18} /> : <Mic size={18} />}
            </button>
          </HoverVolume>
          <HoverVolume label="扬声器音量" value={() => volumeOf("output")} set={(v) => setVolumeOf("output", v)} onOpen={setVol("output")}>
            <button class="screen-btn" aria-busy={output.busy} aria-pressed={output.deafened} aria-label={output.deafened ? "打开耳机" : "关闭耳机"} onClick={() => !output.busy && void toggleDeafen()}>
              {output.deafened ? <HeadphoneOffIcon size={18} /> : <Headphones size={18} />}
            </button>
          </HoverVolume>
        </Show>
        <ScreenViewers bar={() => bar} onOpen={setViewersOpen} volOpen={anyVolOpen} />
        <span class="stage-gap" />
        <Show when={!watchingSelf()}>
          <HoverVolume label="屏幕共享音量" max={SHARE_VOLUME_MAX} value={() => shareVolumeOf(watch.userId)} set={(v) => void setShareVolume(watch.userId, v)} onOpen={setVol("share")}>
            <button class="screen-btn" aria-pressed={muted()} aria-label={muted() ? "取消静音屏幕共享" : "静音屏幕共享"} onClick={() => void toggleShareMute(watch.userId)}>
              {muted() ? <SpeakerOffMark size={18} /> : <Volume2 size={18} />}
            </button>
          </HoverVolume>
        </Show>
        <Show when={watch.mode === "stage"}>
          <button class="screen-btn" data-tip="刷新" aria-label="刷新" disabled={refreshBusy()} onClick={() => void refreshWatch()}>
            <RotateCw size={18} />
          </button>
        </Show>
        <button class="screen-btn" data-tip="悬浮窗" aria-label="悬浮窗" disabled={!watch.generation} onClick={() => void setWatchMode("pip")}>
          <PictureInPicture2 size={18} />
        </button>
        <Show when={watch.mode !== "screen"} fallback={
          <button class="screen-btn" data-tip="退出全屏" aria-label="退出全屏" onClick={() => void setWatchMode("stage")}>
            <Minimize size={18} />
          </button>
        }>
          <Show when={watch.mode === "app"} fallback={
            <button class="screen-btn" data-tip="软件内全屏" aria-label="软件内全屏" onClick={() => void setWatchMode("app")}>
              <Maximize size={18} />
            </button>
          }>
            <button class="screen-btn" data-tip="退出软件内全屏" aria-label="退出软件内全屏" onClick={() => void setWatchMode("stage")}>
              <Shrink size={18} />
            </button>
          </Show>
          <button class="screen-btn" data-tip="全屏" aria-label="全屏" onClick={() => void setWatchMode("screen")}>
            <Fullscreen size={18} />
          </button>
        </Show>
        <button class="screen-btn" data-tip="停止观看" aria-label="停止观看" onClick={() => void stopWatch()}>
          <X size={18} />
        </button>
      </div>
    </div>
  );
}
