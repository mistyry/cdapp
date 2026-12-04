import { For, Show, createEffect, createMemo, createSignal, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import ChevronUp from "lucide-solid/icons/chevron-up";
import Headphones from "lucide-solid/icons/headphones";
import LogOut from "lucide-solid/icons/log-out";
import MessageSquare from "lucide-solid/icons/message-square";
import Mic from "lucide-solid/icons/mic";
import MonitorPlay from "lucide-solid/icons/monitor-play";
import ScreenShare from "lucide-solid/icons/screen-share";
import Undo2 from "lucide-solid/icons/undo-2";
import Volume2 from "lucide-solid/icons/volume-2";
import { dropSelfFromVoice, liveOf, readable, report, selectChannel, session } from "../../stores/session";
import { share } from "../../stores/share";
import { setStageCollapsed, ui } from "../../stores/ui";
import { attachCanvas, clearWatchError, detachCanvas, selfWatchable, startWatch, watch, watching } from "../../stores/watch";
import ScreenView from "./ScreenView";
import { disconnectVoice, isSpeaking, mic, micFailed, output, setPeerVolume, toggleDeafen, toggleMic, togglePeerMute, voice, voiceActive, volumeOf as peerVolume, type VoicePeer } from "../../stores/voice";
import { HeadphoneOffIcon, MicOffIcon, SpeakerOffMark, VoiceIcon } from "../common/icons";
import Collapse from "../common/Collapse";
import { DeviceMenu, HoverVolume, setVolumeOf, volumeOf, type AudioKind } from "./AudioPanel";

export const stageShown = () => voiceActive() && voice.phase !== "connecting" && voice.me !== null;

function channelOf(id: string) {
  for (const g of session.guilds) for (const grp of g.groups) for (const c of grp.channels) if (c.id === id) return c;
  return undefined;
}

function KeptScreen() {
  let canvas!: HTMLCanvasElement;
  onMount(() => attachCanvas(canvas));
  onCleanup(() => detachCanvas(canvas));
  return <canvas ref={canvas} class="screen-canvas stage-kept" aria-hidden="true" />;
}

type StageSnapshot = {
  channelId: string;
  meId: string | null;
  title: string;
  limit: number;
  peers: VoicePeer[];
  liveIds: string[];
  liveCount: number;
  readable: boolean;
  watchingStage: boolean;
  micFailed: boolean;
  selfWatchable: boolean;
};

function Card(p: { peer: VoicePeer; ctx: StageSnapshot; exiting: boolean }) {
  const self = () => p.peer.id === p.ctx.meId;
  const name = () => p.peer.name || "未知用户";
  const live = () => p.ctx.liveIds.includes(p.peer.id);
  const micOff = () => p.peer.serverMute || (self() ? mic.muted || p.ctx.micFailed : p.peer.micOff);
  const headsetOff = () => Boolean(p.peer.serverDeafen) || (self() ? output.deafened : p.peer.headsetOff);
  const speaking = () => !p.exiting && isSpeaking(p.peer.id) && !p.peer.serverMute && !(self() ? mic.muted : p.peer.micOff);
  const peerMuted = () => peerVolume(p.peer.id) === 0;
  const watched = () => !p.exiting && watching() && watch.userId === p.peer.id && watch.channelId === p.ctx.channelId;
  const watchLabel = () => (watched() && watch.mode === "pip" ? "关闭悬浮窗" : watched() && watch.mode === "kept" ? "返回观看" : "观看屏幕共享");
  const [menu, setMenu] = createSignal<{ kind: AudioKind; x: number; y: number } | null>(null);
  const openMenu = (kind: AudioKind) => (e: MouseEvent) => {
    e.preventDefault();
    const r = (e.currentTarget as Element).getBoundingClientRect();
    const half = Math.min(232, window.innerWidth - 24) / 2;
    const x = Math.max(8 + half, Math.min(window.innerWidth - 8 - half, r.left + r.width / 2));
    setMenu((m) => (m?.kind === kind ? null : { kind, x, y: window.innerHeight - r.top }));
  };
  return (
    <div class={`stage-card ${speaking() ? "speaking" : ""}`}>
      <div class="stage-art">
        <Show when={p.peer.avatar} fallback={<span class="stage-initial">{name().slice(0, 1)}</span>}>
          {(src) => <img src={src()} alt="" draggable={false} referrerPolicy="no-referrer" />}
        </Show>
        <Show when={!p.exiting && live() && watched() && watch.mode === "kept"}>
          <KeptScreen />
        </Show>
        <Show when={live()}>
          <span class="stage-live">LIVE</span>
          <span class="stage-sharing">正在屏幕共享</span>
          <Show when={self() ? p.ctx.selfWatchable : true}>
            <button class="stage-watch" onClick={() => !p.exiting && void startWatch(p.ctx.channelId, p.peer.id)}>
              {watched() && (watch.mode === "pip" || watch.mode === "kept") ? <Undo2 size={18} /> : <MonitorPlay size={18} />}{watchLabel()}
            </button>
          </Show>
        </Show>
      </div>
      <div class="stage-ctrl">
        <div class="stage-name">{name()}</div>
        <div class="stage-bar">
          <Show when={self()}>
            <HoverVolume label="麦克风音量" value={() => volumeOf("input")} set={(v) => setVolumeOf("input", v)} onContextMenu={openMenu("input")}>
              <button class="stage-btn" aria-busy={mic.busy} aria-pressed={mic.muted} aria-haspopup="menu" aria-expanded={menu()?.kind === "input"} aria-label={mic.muted ? "取消静音" : "静音"} onClick={() => !mic.busy && void toggleMic()}>
                {micOff() ? <MicOffIcon size={18} /> : <Mic size={18} />}
              </button>
            </HoverVolume>
          </Show>
          <span class="stage-gap" />
          <Show when={self()} fallback={
            <HoverVolume label={`${name()} 的音量`} value={() => peerVolume(p.peer.id)} set={(v) => void setPeerVolume(p.peer.id, v)}>
              <button class="stage-btn" aria-pressed={peerMuted()} aria-label={peerMuted() ? `取消静音 ${name()}` : `静音 ${name()}`} onClick={() => void togglePeerMute(p.peer.id)}>
                {peerMuted() ? <SpeakerOffMark size={18} /> : <Volume2 size={18} />}
              </button>
            </HoverVolume>
          }>
            <HoverVolume label="扬声器音量" value={() => volumeOf("output")} set={(v) => setVolumeOf("output", v)} onContextMenu={openMenu("output")}>
              <button class="stage-btn" aria-busy={output.busy} aria-pressed={output.deafened} aria-haspopup="menu" aria-expanded={menu()?.kind === "output"} aria-label={output.deafened ? "打开耳机" : "关闭耳机"} onClick={() => !output.busy && void toggleDeafen()}>
                {headsetOff() ? <HeadphoneOffIcon size={18} /> : <Headphones size={18} />}
              </button>
            </HoverVolume>
            <button class="stage-btn leave" data-tip="退出频道" aria-label="退出频道" onClick={() => { const c = voice.channelId; void disconnectVoice(); dropSelfFromVoice(c); }}>
              <LogOut size={18} />
            </button>
          </Show>
        </div>
      </div>
      <Show when={menu()} keyed>
        {(m) => (
          <Portal>
            <div class="stage-menu-anchor" style={{ left: `${m.x}px`, bottom: `${m.y}px` }}>
              <DeviceMenu kind={m.kind} x={0} onClose={() => setMenu(null)} />
            </div>
          </Portal>
        )}
      </Show>
    </div>
  );
}

export default function VoiceStage() {
  createEffect(() => {
    if (watch.error) {
      report(watch.error);
      clearWatchError();
    }
  });
  const watchingStage = () => stageShown() && watching() && watch.mode === "stage";
  const snap = createMemo<StageSnapshot>((prev) => {
    if (!stageShown() && prev) return prev;
    const cid = voice.channelId;
    const list = voice.me ? [voice.me, ...voice.peers] : [...voice.peers];
    const ch = channelOf(cid);
    const liveIds = list
      .filter((peer) => (peer.id === voice.me?.id ? share.phase === "live" && share.channelId === cid : Boolean(liveOf(cid, peer.id))))
      .map((peer) => peer.id);
    return {
      channelId: cid,
      meId: voice.me?.id ?? null,
      title: ch?.name ?? "语音频道",
      limit: ch?.limit ?? 0,
      peers: list,
      liveIds,
      liveCount: liveIds.length,
      readable: readable(cid),
      watchingStage: watchingStage(),
      micFailed: micFailed(),
      selfWatchable: selfWatchable(),
    };
  });
  const snapWatchingStage = createMemo(() => snap().watchingStage);
  const collapsed = () => ui.stageCollapsed;
  return (
    <section class={`voice-stage ${snapWatchingStage() ? "watching" : ""} ${collapsed() ? "collapsed" : ""}`} aria-label="语音频道">
      <div class="voice-stage-pad">
        <div class="stage-head">
          <span class="stage-icon"><VoiceIcon /></span>
          <span class="stage-title">{snap().title}</span>
          <span class="stage-count">{snap().peers.length}{snap().limit ? ` / ${snap().limit}` : ""}</span>
          <Show when={snap().liveCount > 0}>
            <span class="stage-live-mark" data-tip={`${snap().liveCount}人正在屏幕共享`} aria-label={`${snap().liveCount}人正在屏幕共享`} role="img"><ScreenShare size={16} /></span>
          </Show>
          <span class="stage-gap" />
          <Show when={snap().readable}>
            <button class="icon-btn" data-tip="频道文字" aria-label="频道文字" onClick={() => void selectChannel(snap().channelId)}>
              <MessageSquare size={18} />
            </button>
          </Show>
          <button class="icon-btn stage-fold" aria-expanded={!collapsed()} data-tip={collapsed() ? "展开" : "折叠"} aria-label={collapsed() ? "展开" : "折叠"} onClick={() => setStageCollapsed(!collapsed())}>
            <ChevronUp size={18} />
          </button>
        </div>
        <Collapse class="stage-body" innerClass="stage-body-inner" open={!collapsed()} resizeKey={snapWatchingStage()}>
          <Show when={snapWatchingStage()} fallback={
            <div class="stage-grid">
              <For each={snap().peers}>{(peer) => <Card peer={peer} ctx={snap()} exiting={!stageShown()} />}</For>
            </div>
          }>
            <Show when={watchingStage()} fallback={<div class="screen-view" aria-hidden="true" />}>
              <ScreenView />
            </Show>
          </Show>
        </Collapse>
      </div>
    </section>
  );
}
