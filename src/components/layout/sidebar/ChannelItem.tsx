import { For, Show, createMemo } from "solid-js";
import CircleHelp from "lucide-solid/icons/circle-question-mark";
import MessageSquare from "lucide-solid/icons/message-square";
import type { Channel, Platform } from "../../../stores/types";
import { channelPermsIn, enterVoice, selectChannel, session } from "../../../stores/session";
import { voice, voiceActive } from "../../../stores/voice";
import { DM_VIEW, ui } from "../../../stores/ui";
import { anchorOf, openUserCard } from "../../../stores/userCard";
import { channelIcon } from "../../../lib/channelIcon";
import { has, Perm } from "../../../lib/perms";
import Avatar from "../../common/Avatar";
import { ArticleIcon, HomeIcon, KookHash, LockIcon, VoiceIcon } from "../../common/icons";
import RoomMember, { LiveMark } from "./RoomMember";

const roomPeers = () => (voice.me ? [voice.me, ...voice.peers] : voice.peers);

export default function ChannelItem(p: { guildId: string; platform: Platform; c: Channel; active: boolean }) {
  const inRoom = createMemo(() => p.c.type === "voice" && voice.channelId === p.c.id && voiceActive() && voice.phase !== "connecting" && voice.me !== null);
  const connectingHere = createMemo(() => voice.channelId === p.c.id && voice.phase === "connecting");
  const preview = createMemo(() => p.c.type === "text" && p.c.preview);
  const unread = createMemo(() => {
    const u = session.unread[p.c.id];
    return u && (u.unread || u.mentions > 0) ? u : undefined;
  });
  const perms = createMemo(() => channelPermsIn(p.guildId, p.platform, p.c));
  const canView = createMemo(() => {
    const pr = perms();
    return pr !== null && has(pr, Perm.VIEW);
  });
  const noView = createMemo(() => (p.c.type === "text" || Boolean(p.c.article)) && !canView());
  const noConnect = createMemo(() => {
    if (p.c.type !== "voice") return false;
    const pr = perms();
    if (pr === null) return session.access[p.guildId]?.status === "ready";
    return !has(pr, Perm.VIEW | Perm.VOICE_CONNECT);
  });
  const icon = createMemo(() => channelIcon(p.c, perms()));
  const canSelectText = createMemo(() => p.c.type === "text" && !noView());
  const canOpenVoiceChat = createMemo(() => p.c.type === "voice" && canView() && (p.platform === "oopz" || inRoom()));
  const canJoin = createMemo(() => p.c.type === "voice" && !noConnect() && !inRoom());
  const selfId = () => (p.platform === "oopz" ? session.oopz?.uid : session.me?.id);
  let armed = false;
  return (
    <>
      <div
        aria-label={[p.c.name, ...icon().parts].join(" ")}
        aria-disabled={noView() || noConnect() || undefined}
        class={`channel ${p.c.type === "unknown" || noView() || noConnect() ? "unsupported" : ""} ${p.active ? "active" : ""} ${preview() ? "has-preview" : ""}`}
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
          <Show when={canOpenVoiceChat()}>
            <button type="button" class="channel-chat-btn" data-tip="频道文字" aria-label="频道文字" onClick={(e) => { e.stopPropagation(); void selectChannel(p.c.id); }}>
              <MessageSquare size={14} stroke-width={1.8} />
            </button>
          </Show>
          <Show when={p.c.type === "voice"}>
            <span class="len">{p.c.limit ? `${String(p.c.users?.length ?? 0).padStart(2, "0")}/${p.c.limit}` : p.c.users?.length ?? 0}</span>
          </Show>
          <Show when={unread() && !p.active ? unread() : undefined}>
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
            const openCard = (el: HTMLElement) => {
              void openUserCard({
                userId: u.id,
                platform: p.platform,
                guildId: p.guildId || (ui.view && ui.view !== DM_VIEW ? ui.view : undefined),
                anchor: anchorOf(el),
                trigger: el,
                seed: {
                  id: u.id,
                  displayName: u.name,
                  identifyNum: u.tag,
                  publicId: p.platform === "oopz" ? u.pid || u.commonId || u.tag : u.tag ? `#${u.tag}` : "",
                  avatar: u.avatar,
                  online: true,
                },
              });
            };
            return (
              <div
                class="voice-member clickable"
                classList={{ elsewhere: elsewhere() }}
                role="button"
                tabIndex={0}
                data-tip={elsewhere() ? "已在其他设备连接" : undefined}
                aria-label={`查看 ${u.name} 的资料`}
                aria-description={elsewhere() ? "已在其他设备连接" : undefined}
                onClick={(e) => openCard(e.currentTarget)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    openCard(e.currentTarget);
                  }
                }}
              >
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
