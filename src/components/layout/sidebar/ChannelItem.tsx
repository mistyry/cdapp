import { For, Show } from "solid-js";
import CircleHelp from "lucide-solid/icons/circle-question-mark";
import MessageSquare from "lucide-solid/icons/message-square";
import Settings from "lucide-solid/icons/settings";
import UserPlus from "lucide-solid/icons/user-plus";
import type { Channel, Platform } from "../../../stores/types";
import { enterVoice, permsOf, readable, selectChannel, session, voiceBlock } from "../../../stores/session";
import { voice, voiceActive } from "../../../stores/voice";
import { currentChannelId } from "../../../stores/ui";
import { channelIcon } from "../../../lib/channelIcon";
import Avatar from "../../common/Avatar";
import { ArticleIcon, HomeIcon, KookHash, LockIcon, VoiceIcon } from "../../common/icons";
import RoomMember, { LiveMark } from "./RoomMember";

const roomPeers = () => (voice.me ? [voice.me, ...voice.peers] : voice.peers);

export default function ChannelItem(p: { c: Channel; platform: Platform }) {
  const active = () => currentChannelId() === p.c.id;
  const inRoom = () => p.c.type === "voice" && voice.channelId === p.c.id && voiceActive() && voice.phase !== "connecting" && voice.me !== null;
  const connectingHere = () => voice.channelId === p.c.id && voice.phase === "connecting";
  const preview = () => p.c.type === "text" && p.c.preview;
  const unread = () => {
    const u = session.unread[p.c.id];
    return u && (u.unread || u.mentions > 0) ? u : undefined;
  };
  const noView = () => (p.c.type === "text" || p.c.article) && !readable(p.c.id);
  const noConnect = () => p.c.type === "voice" && voiceBlock(p.c.id) === "denied";
  const icon = () => channelIcon(p.c, permsOf(p.c.id));
  const canSelectText = () => p.c.type === "text" && !noView();
  const canOpenVoiceChat = () => p.c.type === "voice" && readable(p.c.id) && (p.platform === "oopz" || inRoom());
  const canJoin = () => p.c.type === "voice" && !noConnect() && !inRoom();
  const selfId = () => (p.platform === "oopz" ? session.oopz?.uid : session.me?.id);
  let armed = false;
  return (
    <>
      <div
        aria-label={[p.c.name, ...icon().parts].join(" ")}
        aria-disabled={noView() || noConnect() || undefined}
        class={`channel ${p.c.type === "unknown" || noView() || noConnect() ? "unsupported" : ""} ${active() ? "active" : ""} ${preview() ? "has-preview" : ""}`}
        role={canSelectText() || p.c.type === "voice" ? "button" : undefined}
        tabIndex={canSelectText() || canJoin() ? 0 : undefined}
        data-focus-tip={canJoin() ? "再次点击进入频道" : undefined}
        onPointerDown={(e) => (armed = !(e.target as Element).closest(".channel-chat-btn") && canJoin() && document.activeElement === e.currentTarget)}
        onKeyDown={(e) => {
          if ((e.target as Element).closest(".channel-chat-btn")) return;
          if (e.key !== "Enter" && e.key !== " ") return;
          e.preventDefault();
          if (canSelectText()) void selectChannel(p.c.id);
          else if (canJoin()) void enterVoice(p.c.id);
        }}
        onClick={(e) => {
          if ((e.target as Element).closest(".channel-chat-btn")) return;
          if (canSelectText()) void selectChannel(p.c.id);
          else if (armed && canJoin()) void enterVoice(p.c.id);
          armed = false;
        }}
      >
        <div class="channel-row">
          <span class="type" role="img" aria-label={icon().label} data-tip={icon().label}>
            {icon().home ? <HomeIcon restricted={icon().restricted} />
              : icon().base === "text" ? <KookHash restricted={icon().restricted} />
              : icon().base === "article" ? <ArticleIcon restricted={icon().restricted} />
              : icon().lock ? <LockIcon restricted={icon().restricted} />
              : icon().base === "voice" ? <VoiceIcon restricted={icon().restricted} />
              : <CircleHelp size={16} stroke-width={1.8} aria-hidden="true" />}
          </span>
          <span class="label">{p.c.name}</span>
          <Show when={canSelectText() && p.platform === "kook"}>
            <span class="ctrl"><UserPlus size={16} stroke-width={1.6} /><Settings size={16} stroke-width={1.6} /></span>
          </Show>
          <Show when={canOpenVoiceChat()}>
            <button type="button" class="channel-chat-btn" data-tip="频道文字" aria-label="频道文字" onClick={(e) => { e.stopPropagation(); void selectChannel(p.c.id); }}>
              <MessageSquare size={14} stroke-width={1.8} />
            </button>
          </Show>
          <Show when={p.c.type === "voice"}>
            <span class="len">{p.c.limit ? `${String(p.c.users?.length ?? 0).padStart(2, "0")}/${p.c.limit}` : p.c.users?.length ?? 0}</span>
          </Show>
          <Show when={unread() && !active() ? unread() : undefined}>
            {(u) => (
              <Show when={u().mentions > 0} fallback={<span class="dot" data-tip="有未读消息" aria-label="有未读消息" role="img" />}>
                <span class="badge at" data-tip={`${u().mentions} 条提及`} aria-label={`${u().mentions} 条提及`}>@{u().mentions > 1 ? u().mentions : ""}</span>
              </Show>
            )}
          </Show>
        </div>
        <Show when={preview()}><div class="preview">{p.c.preview}</div></Show>
      </div>
      <Show when={inRoom()} fallback={
        <For each={connectingHere() ? p.c.users?.filter((u) => u.id !== selfId()) : p.c.users}>
          {(u) => {
            const elsewhere = () => u.id === selfId() && !(voice.channelId === p.c.id && voiceActive());
            return (
              <div class="voice-member" classList={{ elsewhere: elsewhere() }} data-tip={elsewhere() ? "已在其他设备连接" : undefined}
                aria-label={elsewhere() ? `${u.name} 已在其他设备连接` : undefined}>
                <Avatar user={u} size={24} /><span class="voice-name">{u.name}</span>
                <Show when={u.live}><LiveMark /></Show>
              </div>
            );
          }}
        </For>
      }>
        <For each={roomPeers()}>{(peer) => <RoomMember peer={peer} />}</For>
      </Show>
    </>
  );
}
