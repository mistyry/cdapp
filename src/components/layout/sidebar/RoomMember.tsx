import { Show, createSignal, onCleanup } from "solid-js";
import HeadphoneOff from "lucide-solid/icons/headphone-off";
import Mic from "lucide-solid/icons/mic";
import MicOff from "lucide-solid/icons/mic-off";
import ScreenShare from "lucide-solid/icons/screen-share";
import { guildOfAny, liveOf } from "../../../stores/session";
import { share } from "../../../stores/share";
import { DM_VIEW, ui } from "../../../stores/ui";
import { anchorOf, closeUserCard, onUserCardOpen, openUserCard } from "../../../stores/userCard";
import { isSpeaking, mic, micFailed, micText, output, voice, volumeOf, type VoicePeer } from "../../../stores/voice";
import { selfWatchable, watchFromList } from "../../../stores/watch";
import Avatar from "../../common/Avatar";
import { SpeakerOffMark } from "../../common/icons";
import MemberMenu from "./MemberMenu";

export function LiveMark(p: { watch?: () => void }) {
  return (
    <Show when={p.watch} fallback={<span class="voice-speaking live-mark" data-tip="正在屏幕共享" aria-label="正在屏幕共享" role="img"><ScreenShare size={14} /></span>}>
      {(go) => (
        <button type="button" class="voice-speaking live-mark live-watch" data-tip="观看屏幕共享" aria-label="观看屏幕共享" onClick={(e) => { e.stopPropagation(); go()(); }}>
          <ScreenShare size={14} />
        </button>
      )}
    </Show>
  );
}

export default function RoomMember(p: { peer: VoicePeer }) {
  const user = () => ({ id: p.peer.id, name: p.peer.name || "未知用户", avatar: p.peer.avatar || undefined, online: true });
  const [menu, setMenu] = createSignal<{ x: number; y: number } | null>(null);
  onCleanup(onUserCardOpen(() => setMenu(null)));
  const self = () => p.peer.id === voice.me?.id;
  const micOff = () => (self() ? mic.muted || micFailed() : p.peer.micOff);
  const micOffTip = () => (self() && micFailed() ? micText() : "已关闭麦克风");
  const headsetOff = () => (self() ? output.deafened : p.peer.headsetOff);
  const openCard = (el: HTMLElement) => {
    setMenu(null);
    const g = guildOfAny(voice.channelId);
    void openUserCard({
      userId: p.peer.id,
      platform: g?.platform ?? voice.platform ?? "kook",
      guildId: g?.id ?? (ui.view && ui.view !== DM_VIEW ? ui.view : undefined),
      anchor: anchorOf(el),
      trigger: el,
      seed: {
        id: p.peer.id,
        displayName: p.peer.name,
        avatar: p.peer.avatar || undefined,
        online: true,
      },
    });
  };
  const open = (e: MouseEvent) => {
    e.preventDefault();
    closeUserCard(false);
    setMenu({ x: e.clientX, y: e.clientY });
  };
  return (
    <>
      <div
        class={`voice-member clickable ${isSpeaking(p.peer.id) ? "speaking" : ""}`}
        role="button"
        tabIndex={0}
        aria-label={`查看 ${user().name} 的资料`}
        onClick={(e) => {
          if ((e.target as Element).closest(".live-watch")) return;
          openCard(e.currentTarget);
        }}
        onKeyDown={(e) => {
          if ((e.target as Element).closest(".live-watch")) return;
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            openCard(e.currentTarget);
          }
        }}
        onContextMenu={open}
        aria-haspopup="menu"
        aria-expanded={menu() !== null}
      >
        <Avatar user={user()} size={24} />
        <span class="voice-name">{user().name}</span>
        <Show when={isSpeaking(p.peer.id) && !micOff() && !p.peer.serverMute}><span class="voice-speaking" aria-label="正在说话" role="img"><Mic size={14} /></span></Show>
        <Show when={self() ? share.phase === "live" : liveOf(voice.channelId, p.peer.id)}>
          <LiveMark watch={!self() || selfWatchable() ? () => void watchFromList(p.peer.id) : undefined} />
        </Show>
        <Show when={p.peer.serverMute} fallback={<Show when={micOff()}><span data-tip={micOffTip()} aria-label={micOffTip()} role="img"><MicOff size={14} /></span></Show>}>
          <span class="server-off" data-tip="已被服务器闭麦" aria-label="已被服务器闭麦" role="img"><MicOff size={14} /></span>
        </Show>
        <Show when={p.peer.serverDeafen} fallback={<Show when={headsetOff()}><span data-tip="已关闭耳机" aria-label="已关闭耳机" role="img"><HeadphoneOff size={14} /></span></Show>}>
          <span class="server-off" data-tip="已被服务器静音" aria-label="已被服务器静音" role="img"><HeadphoneOff size={14} /></span>
        </Show>
        <Show when={!self() && volumeOf(p.peer.id) === 0}><span data-tip="已静音" aria-label="已静音" role="img"><SpeakerOffMark size={14} /></span></Show>
      </div>
      <Show when={menu()}>
        {(m) => <MemberMenu peer={p.peer} self={self()} name={user().name} x={m().x} y={m().y} onClose={() => setMenu(null)} />}
      </Show>
    </>
  );
}
