import { For, type JSX, Show, createSignal, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import Check from "lucide-solid/icons/check";
import ChevronRight from "lucide-solid/icons/chevron-right";
import Volume2 from "lucide-solid/icons/volume-2";
import { anyMod, banFromGuild, kickFromGuild, kickFromVoice, modPerms, moveTargets, moveToVoice, setServerMute } from "../../../stores/moderation";
import { liveOf } from "../../../stores/session";
import { SHARE_VOLUME_MAX, mic, output, peerDenoised, setPeerDenoise, setPeerVolume, shareVolumeOf, toggleDeafen, toggleMic, togglePeerMute, voice, volumeOf, type VoicePeer } from "../../../stores/voice";
import { setShareVolume, toggleShareMute } from "../../../stores/watch";
import { wheelAdjust } from "../../../lib/wheelStep";
import RangeSlider from "../../common/RangeSlider";
import { SpeakerOffMark } from "../../common/icons";

type ToggleItem = (label: string, on: boolean, act: () => void, danger?: boolean) => JSX.Element;

function ModSection(p: { peer: VoicePeer; onDone: () => void; toggleItem: ToggleItem }) {
  const ch = () => voice.channelId;
  const perms = () => modPerms(ch());
  const [moveOpen, setMoveOpen] = createSignal(false);
  let subMenu: HTMLDivElement | undefined;
  let closeTimer: ReturnType<typeof setTimeout> | undefined;
  const openSub = () => { clearTimeout(closeTimer); setMoveOpen(true); };
  const closeSub = () => { clearTimeout(closeTimer); closeTimer = setTimeout(() => setMoveOpen(false), 200); };
  onCleanup(() => clearTimeout(closeTimer));
  let subHost!: HTMLDivElement;
  const placeSub = (el: HTMLDivElement) => {
    const host = subHost.getBoundingClientRect();
    const menu = subHost.closest(".member-menu")!.getBoundingClientRect();
    const r = el.getBoundingClientRect();
    const right = menu.right + 4;
    const x = right + r.width <= innerWidth - 8 ? right : Math.max(8, menu.left - 4 - r.width);
    const y = Math.max(8, Math.min(host.top - 6, innerHeight - r.height - 8));
    el.style.left = `${x}px`;
    el.style.top = `${y}px`;
    el.style.visibility = "visible";
  };
  const [armed, setArmed] = createSignal<"kick" | "ban" | null>(null);
  const [error, setError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  const act = async (f: () => Promise<string | null>, close = true) => {
    if (busy()) return;
    setBusy(true);
    setError(null);
    const err = await f();
    setBusy(false);
    if (err) setError(err);
    else if (close) p.onDone();
  };
  const confirmThen = (key: "kick" | "ban", f: () => Promise<string | null>) => {
    if (armed() !== key) return void setArmed(key);
    setArmed(null);
    void act(f);
  };
  return (
    <Show when={anyMod(perms())}>
      <div class="menu-sep" role="separator" />
      <Show when={perms().voiceManage}>
        <button class="audio-item danger" role="menuitem" disabled={busy()} onClick={() => void act(() => kickFromVoice(ch(), p.peer.id))}>踢出语音频道</button>
      </Show>
      <Show when={perms().kick}>
        <button class="audio-item danger" role="menuitem" disabled={busy()} onClick={() => confirmThen("kick", () => kickFromGuild(ch(), p.peer.id))}>
          {armed() === "kick" ? "确认踢出服务器" : "踢出服务器"}
        </button>
      </Show>
      <Show when={perms().ban}>
        <button class="audio-item danger" role="menuitem" disabled={busy()} onClick={() => confirmThen("ban", () => banFromGuild(ch(), p.peer.id))}>
          {armed() === "ban" ? "确认踢出并加入黑名单" : "踢出并加入黑名单"}
        </button>
      </Show>
      <Show when={perms().voiceManage}>
        <div class="menu-sub-host" ref={subHost} onPointerEnter={openSub} onPointerLeave={closeSub}>
          <button class="audio-item" role="menuitem" aria-haspopup="menu" aria-expanded={moveOpen()}
            onClick={() => setMoveOpen(true)}
            onKeyDown={(e) => {
              if (e.key !== "ArrowRight") return;
              e.preventDefault();
              setMoveOpen(true);
              queueMicrotask(() => subMenu?.querySelector<HTMLElement>("button")?.focus());
            }}>
            <span class="audio-name">移动到其他语音频道</span>
            <span class="menu-trail menu-caret"><ChevronRight size={16} /></span>
          </button>
          <Show when={moveOpen()}>
            <Portal>
            <div class="member-menu menu-sub" onPointerEnter={openSub} onPointerLeave={closeSub} ref={(el) => { subMenu = el; requestAnimationFrame(() => placeSub(el)); }} role="menu" aria-label="移动到其他语音频道"
              onKeyDown={(e) => {
                if (e.key !== "ArrowLeft") return;
                e.preventDefault();
                setMoveOpen(false);
                subHost.querySelector<HTMLElement>("button")?.focus();
              }}>
              <For each={moveTargets(ch())} fallback={<div class="audio-note">没有其他语音频道</div>}>
                {(c) => (
                  <button class="audio-item" role="menuitem" disabled={busy()} onClick={() => void act(() => moveToVoice(c.id, p.peer.id, ch()))}>
                    <span class="audio-name">{c.name}</span>
                  </button>
                )}
              </For>
            </div>
            </Portal>
          </Show>
        </div>
      </Show>
      <Show when={perms().mute}>
        {p.toggleItem("服务器闭麦", p.peer.serverMute, () => void act(() => setServerMute(ch(), p.peer.id, "mute", !p.peer.serverMute), false), true)}
      </Show>
      <Show when={perms().deafen}>
        {p.toggleItem("服务器静音", Boolean(p.peer.serverDeafen), () => void act(() => setServerMute(ch(), p.peer.id, "deafen", !p.peer.serverDeafen), false), true)}
      </Show>
      <Show when={error()}>{(m) => <div class="audio-note warn" role="alert">{m()}</div>}</Show>
    </Show>
  );
}

export default function MemberMenu(p: { peer: VoicePeer; self: boolean; name: string; x: number; y: number; onClose: () => void }) {
  let root!: HTMLDivElement;
  const [pos, setPos] = createSignal({ x: p.x, y: p.y });
  onMount(() => {
    const r = root.getBoundingClientRect();
    setPos({ x: Math.max(8, Math.min(p.x, innerWidth - r.width - 8)), y: Math.max(8, Math.min(p.y, innerHeight - r.height - 8)) });
    root.querySelector<HTMLElement>("button, [role=slider]")?.focus();
  });
  const onDown = (e: PointerEvent) => {
    const t = e.target as Element;
    if (!root.contains(t) && !t.closest?.(".member-menu")) p.onClose();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== "Escape") return;
    e.stopPropagation();
    p.onClose();
  };
  document.addEventListener("pointerdown", onDown, true);
  document.addEventListener("keydown", onKey, true);
  window.addEventListener("blur", p.onClose);
  onCleanup(() => {
    document.removeEventListener("pointerdown", onDown, true);
    document.removeEventListener("keydown", onKey, true);
    window.removeEventListener("blur", p.onClose);
  });
  const toggleItem = (label: string, on: boolean, act: () => void, danger = false) => (
    <button class="audio-item" classList={{ danger }} role="menuitemcheckbox" aria-checked={on} onClick={act}>
      <span class="audio-name">{label}</span>
      <span class="menu-trail menu-check" classList={{ on }}><span>{on ? <Check size={12} stroke-width={3} /> : null}</span></span>
    </button>
  );
  return (
    <Portal>
      <div class="member-menu" ref={root} role="menu" aria-label={p.name} style={{ left: `${pos().x}px`, top: `${pos().y}px` }} onContextMenu={(e) => e.preventDefault()}>
        <Show when={p.self} fallback={
          <div class="member-volume">
            <div class="member-volume-head">用户音量</div>
            <div class="member-volume-row" onWheel={wheelAdjust(() => volumeOf(p.peer.id), (v) => void setPeerVolume(p.peer.id, v), () => 200)}>
              <RangeSlider value={volumeOf(p.peer.id)} max={200} label={`${p.name} 的音量`} onInput={(v) => void setPeerVolume(p.peer.id, v)} />
              <button class="icon-btn menu-trail" aria-pressed={volumeOf(p.peer.id) === 0} data-tip={volumeOf(p.peer.id) === 0 ? "取消静音" : "静音"} aria-label={volumeOf(p.peer.id) === 0 ? "取消静音" : "静音"} onClick={() => void togglePeerMute(p.peer.id)}>
                {volumeOf(p.peer.id) === 0 ? <SpeakerOffMark size={18} /> : <Volume2 size={18} />}
              </button>
            </div>
            <Show when={liveOf(voice.channelId, p.peer.id)}>
              <div class="member-volume-head">屏幕共享音量</div>
              <div class="member-volume-row" onWheel={wheelAdjust(() => shareVolumeOf(p.peer.id), (v) => void setShareVolume(p.peer.id, v), () => SHARE_VOLUME_MAX)}>
                <RangeSlider value={shareVolumeOf(p.peer.id)} max={SHARE_VOLUME_MAX} label={`${p.name} 的屏幕共享音量`} onInput={(v) => void setShareVolume(p.peer.id, v)} />
                <button class="icon-btn menu-trail" aria-pressed={shareVolumeOf(p.peer.id) === 0} data-tip={shareVolumeOf(p.peer.id) === 0 ? "取消静音屏幕共享" : "静音屏幕共享"} aria-label={shareVolumeOf(p.peer.id) === 0 ? "取消静音屏幕共享" : "静音屏幕共享"} onClick={() => void toggleShareMute(p.peer.id)}>
                  {shareVolumeOf(p.peer.id) === 0 ? <SpeakerOffMark size={18} /> : <Volume2 size={18} />}
                </button>
              </div>
            </Show>
            {toggleItem("降噪", peerDenoised(p.peer.id), () => void setPeerDenoise(p.peer.id, !peerDenoised(p.peer.id)))}
            <ModSection peer={p.peer} onDone={p.onClose} toggleItem={toggleItem} />
          </div>
        }>
          {toggleItem("关闭麦克风", mic.muted, () => void toggleMic())}
          {toggleItem("关闭耳机", output.deafened, () => void toggleDeafen())}
        </Show>
      </div>
    </Portal>
  );
}
