import { For, Show, createEffect, createSignal, on, onCleanup } from "solid-js";
import { Portal } from "solid-js/web";
import AudioLines from "lucide-solid/icons/audio-lines";
import AudioWaveform from "lucide-solid/icons/audio-waveform";
import Headphones from "lucide-solid/icons/headphones";
import Keyboard from "lucide-solid/icons/keyboard";
import Mic from "lucide-solid/icons/mic";
import Monitor from "lucide-solid/icons/monitor";
import PhoneOff from "lucide-solid/icons/phone-off";
import X from "lucide-solid/icons/x";
import { dropSelfFromVoice, enterVoice, session } from "../../../stores/session";
import { canGoLive, canRejoin, denoise, dismissVoice, disconnectVoice, inputMode, latencyLevel, mic, micFailed, output, pttHeld, setDenoise, toggleDeafen, toggleMic, voice, voiceActive, voicePlatform, voiceStatusText } from "../../../stores/voice";
import { retryShareSdk, shareSdkReady, shareSdkState } from "../../../stores/sounds";
import { share, sharing, stopShare } from "../../../stores/share";
import { wheelAdjust } from "../../../lib/wheelStep";
import { DenoiseMenu, DeviceMenu, ModeMenu, VolumePop, setVolumeOf, volumeOf as volumeOf_, type AudioKind } from "../AudioPanel";
import { openSharePicker } from "../ScreenSharePicker";
import { DenoiseOff, HeadphoneOffIcon, MicOffIcon } from "../../common/icons";

const shareStatus = () => (share.phase === "live" && share.fps ? `${share.width}×${share.height} ${share.fps} 帧` : undefined);

function LatencyBars() {
  const level = () => {
    const r = voice.rtt;
    if (voice.phase === "connecting") return 3;
    if (voice.phase !== "connected") return 0;
    if (r === null) return 3;
    return latencyLevel(r);
  };
  const tip = () => (voice.phase === "connected" || voice.phase === "connecting" ? `${voice.phase === "connected" ? voice.rtt ?? 0 : 0} ms` : voiceStatusText());
  return (
    <div class={`latency-bars l${level()} ${voice.phase}`} data-tip={tip()} role="img" aria-label={tip()}>
      <For each={[1, 2, 3]}>{(i) => <span style={{ height: `${Math.round((i * 100) / 3)}%` }} classList={{ on: i <= level() }} />}</For>
    </div>
  );
}

export default function VoiceBox() {
  const name = () => {
    for (const g of session.guilds) for (const grp of g.groups) for (const c of grp.channels) if (c.id === voice.channelId) return c.name;
    return "语音频道";
  };
  const [menu, setMenu] = createSignal<{ kind: AudioKind | "denoise" | "mode"; x: number; y: number } | null>(null);
  const [hover, setHover] = createSignal<AudioKind | null>(null);
  const [dragging, setDragging] = createSignal(false);
  let leaveTimer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(leaveTimer));
  const show = (k: AudioKind) => { clearTimeout(leaveTimer); setHover(k); };
  const hide = (k: AudioKind) => {
    clearTimeout(leaveTimer);
    leaveTimer = setTimeout(() => !dragging() && hover() === k && setHover(null), 150);
  };
  const hoverProps = (k: AudioKind) => ({
    onPointerEnter: () => show(k),
    onPointerLeave: () => hide(k),
    onFocusIn: () => show(k),
    onFocusOut: (e: FocusEvent) => !(e.currentTarget as Element).contains(e.relatedTarget as Node) && setHover(null),
  });
  const [justConnected, setJustConnected] = createSignal(false);
  let flash: ReturnType<typeof setTimeout> | undefined;
  createEffect(on(() => voice.phase, (ph, prev) => {
    clearTimeout(flash);
    setJustConnected(ph === "connected" && (prev === "connecting" || prev === "reconnecting"));
    if (justConnected()) flash = setTimeout(() => setJustConnected(false), 1000);
  }));
  onCleanup(() => clearTimeout(flash));
  const label = () =>
    voice.phase === "connecting" || voice.phase === "reconnecting" ? { text: "连接中", cls: "pending" }
      : justConnected() ? { text: "已连接", cls: "done" }
        : null;
  const openMenu = (e: MouseEvent, kind: AudioKind | "denoise" | "mode") => {
    e.preventDefault();
    setHover(null);
    const btn = (e.currentTarget as Element).getBoundingClientRect();
    const half = Math.min(232, window.innerWidth - 24) / 2;
    const x = Math.max(8 + half, Math.min(window.innerWidth - 8 - half, btn.left + btn.width / 2));
    setMenu((m) => (m?.kind === kind ? null : { kind, x, y: window.innerHeight - btn.top }));
  };
  let modeBtn: HTMLButtonElement | undefined;
  let dnBtn: HTMLButtonElement | undefined;
  let inBtn: HTMLButtonElement | undefined;
  let outBtn: HTMLButtonElement | undefined;
  return (
    <div class="voice-box">
      <Show when={voice.phase !== "idle" && (voice.phase !== "disconnected" || canRejoin())}>
        <div class={`voice-status ${voice.phase}`}>
          <LatencyBars />
          <Show when={label()} fallback={<div class="voice-channel">{name()}</div>}>
            {(t) => <div class={`voice-channel ${t().cls}`} role="status">{t().text}</div>}
          </Show>
          <Show when={canRejoin()}>
            <button class="rejoin-btn" onClick={() => canRejoin() && void enterVoice(voice.channelId)}>重新加入</button>
          </Show>
          <Show when={voiceActive()} fallback={<button class="icon-btn" data-tip="关闭" aria-label="关闭" onClick={dismissVoice}><X size={18} /></button>}>
            <button class="icon-btn danger" data-tip="断开语音" aria-label="断开语音" onClick={() => { const c = voice.channelId; void disconnectVoice(); dropSelfFromVoice(c); }}><PhoneOff size={18} /></button>
          </Show>
        </div>
      </Show>
      <Show when={voiceActive()}>
        <div class="voice-share">
          <Show when={sharing()} fallback={<>
            <button class="share-btn" disabled={!canGoLive() || !shareSdkReady()} onClick={openSharePicker}><Monitor size={18} />屏幕共享</button>
            <Show when={shareSdkState.phase === "loading"}><div class="audio-note" role="status">正在准备共享组件</div></Show>
            <Show when={shareSdkState.phase === "failed"}>
              <div class="audio-note warn" role="status">{shareSdkState.message || "共享组件不可用"}</div>
              <button class="link-btn" onClick={() => void retryShareSdk(voicePlatform())}>重试共享组件</button>
            </Show>
          </>}>
            <div class="share-live">
              <button class="share-btn" disabled={share.phase !== "live"} onClick={openSharePicker}
                aria-label="共享画质" aria-description={shareStatus()}>
                <Monitor size={18} />{share.phase === "live" ? `${share.resolution}p ${share.frameRate} 帧` : "正在开启共享"}
              </button>
              <button class="share-stop" data-tip="停止共享" aria-label="停止共享" onClick={() => void stopShare()}><X size={18} /></button>
            </div>
          </Show>
        </div>
      </Show>
      <div class="voice-ctrls">
        <button
          ref={modeBtn}
          class="mode"
          classList={{ held: pttHeld() }}
          aria-haspopup="menu"
          aria-expanded={menu()?.kind === "mode"}
          aria-label="输入模式"
          data-tip="切换输入模式"
          onClick={(e) => openMenu(e, "mode")}
        >
          {inputMode() === "ptt" ? <Keyboard size={16} /> : <AudioWaveform size={16} />}
          {inputMode() === "ptt" ? "按键说话" : "语音感应"}
        </button>
        <div class="ctrls">
          <button
            ref={dnBtn}
            class="icon-btn"
            aria-pressed={denoise()}
            aria-haspopup="menu"
            aria-expanded={menu()?.kind === "denoise"}
            onContextMenu={(e) => openMenu(e, "denoise")}
            data-tip={denoise() ? "关闭降噪" : "开启降噪"}
            aria-label={denoise() ? "关闭降噪" : "开启降噪"}
            onClick={() => void setDenoise(!denoise())}
          >
            {denoise() ? <AudioLines size={20} /> : <DenoiseOff size={20} />}
          </button>
          <div class="ctrl-wrap" {...hoverProps("input")} onContextMenu={(e) => openMenu(e, "input")} onWheel={wheelAdjust(() => volumeOf_("input"), (v) => setVolumeOf("input", v), () => 200)}>
            <button
              ref={inBtn}
              class="icon-btn"
              aria-busy={mic.busy}
              aria-pressed={mic.muted}
              aria-haspopup="menu"
              aria-expanded={menu()?.kind === "input"}
              aria-label={mic.muted ? "取消静音" : "静音"}
              onClick={() => !mic.busy && void toggleMic()}
            >
              {mic.muted || micFailed() ? <MicOffIcon size={20} /> : <Mic size={20} />}
            </button>
            <Show when={hover() === "input" && !menu()}><VolumePop kind="input" onDrag={setDragging} /></Show>
          </div>
          <div class="ctrl-wrap" {...hoverProps("output")} onContextMenu={(e) => openMenu(e, "output")} onWheel={wheelAdjust(() => volumeOf_("output"), (v) => setVolumeOf("output", v), () => 200)}>
            <button
              ref={outBtn}
              class="icon-btn"
              aria-busy={output.busy}
              aria-pressed={output.deafened}
              aria-haspopup="menu"
              aria-expanded={menu()?.kind === "output"}
              aria-label={output.deafened ? "打开耳机" : "关闭耳机"}
              onClick={() => !output.busy && void toggleDeafen()}
            >
              {output.deafened ? <HeadphoneOffIcon size={20} /> : <Headphones size={20} />}
            </button>
            <Show when={hover() === "output" && !menu()}><VolumePop kind="output" onDrag={setDragging} /></Show>
          </div>
        </div>
        <Show when={menu()} keyed>
          {(m) => {
            const close = (refocus: boolean) => { const b = m.kind === "mode" ? modeBtn : m.kind === "denoise" ? dnBtn : m.kind === "input" ? inBtn : outBtn; setMenu(null); if (refocus) b?.focus(); };
            return (
              <Portal>
                <div class="pop-anchor" style={{ left: `${m.x}px`, bottom: `${m.y}px` }}>
                  {m.kind === "mode" ? <ModeMenu onClose={close} /> : m.kind === "denoise" ? <DenoiseMenu x={0} onClose={close} /> : <DeviceMenu kind={m.kind} x={0} onClose={close} />}
                </div>
              </Portal>
            );
          }}
        </Show>
      </div>
    </div>
  );
}
