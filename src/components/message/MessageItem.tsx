import { For, Match, Show, Switch, createEffect, createSignal, on, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import Ellipsis from "lucide-solid/icons/ellipsis";
import MessageSquare from "lucide-solid/icons/message-square";
import Pencil from "lucide-solid/icons/pencil";
import Reply from "lucide-solid/icons/reply";
import SmilePlus from "lucide-solid/icons/face-slightly-smiling-plus";
import Trash2 from "lucide-solid/icons/trash";
import type { Message, Reaction } from "../../stores/types";
import { emojiUrl } from "../../lib/kmarkdown";
import { Kind, isText, label, sizeText, type OopzAttachment } from "../../lib/content";
import { canDelete, canEdit, canReact, deleteMessage, dmPlatform, editMessage, guildPlatform, isReacting, reactFailed, jumpTo, plainContent, session, toggleReaction } from "../../stores/session";
import { currentKey, currentMsgKey, setUi } from "../../stores/ui";
import Avatar from "../common/Avatar";
import Kmd, { open } from "./Kmd";
import CardView from "./CardView";
import EmbedView from "./EmbedView";
import { AudioPlayer, InteractView, ItemView, Picture, VideoPlayer } from "./MediaView";
import EmojiPicker from "./EmojiPicker";
import { decodeReactionEmoji, hasPrivateUse, isValidCustomEmojiId, oopzEmojiUrl, oopzPuaHex, oopzPuaName, reactionOf } from "../../lib/emoji";
import { extraOopzMediaOf, singleImageMeta } from "../../stores/mediaViewer";
import { ui } from "../../stores/ui";
import { anchorOf, openUserCard } from "../../stores/userCard";
import { titleTop } from "../../stores/window";

function ExtraOopzItem(p: { att: OopzAttachment; msgId: string; slot: string }) {
  const kind = () => p.att.attachmentType.toUpperCase();
  return (
    <Switch fallback={
      <Picture
        src={p.att.url!}
        alt={p.att.displayName}
        name={p.att.displayName}
        size={p.att.fileSize}
        width={p.att.width}
        height={p.att.height}
        sticker={kind() === "STICKER"}
        msgId={p.msgId}
        slot={p.slot}
      />
    }>
      <Match when={kind() === "VIDEO"}>
        <VideoPlayer
          url={p.att.url}
          poster={p.att.previewImage}
          name={p.att.displayName}
          size={p.att.fileSize}
          duration={p.att.duration}
          width={p.att.width}
          height={p.att.height}
          msgId={p.msgId}
          slot={p.slot}
        />
      </Match>
      <Match when={kind() === "AUDIO"}>
        <AudioPlayer url={p.att.url} name={p.att.displayName} size={p.att.fileSize} duration={p.att.duration} />
      </Match>
      <Match when={kind() === "FILE"}>
        <div class="msg-file">
          {"[文件] "}
          <a class="link" href={p.att.url!} rel="noopener noreferrer" target="_blank" onClick={(e) => open(e, p.att.url!)}>
            {p.att.displayName || "下载"}
          </a>
          <Show when={p.att.fileSize}><span class="size">{sizeText(p.att.fileSize!)}</span></Show>
        </div>
      </Match>
    </Switch>
  );
}

function Body(p: { msg: Message }) {
  const extraMedia = () => extraOopzMediaOf(p.msg);
  const imgMeta = () => singleImageMeta(p.msg);
  const isOopz = () => p.msg.platform === "oopz";
  return (
    <>
      <Switch fallback={<div class="msg-fallback">{label(p.msg.type, p.msg.attachment, p.msg.sticker)}</div>}>
        <Match when={isText(p.msg.type)}>
          <Show
            when={p.msg.interactImgs?.length}
            fallback={
              <>
                <Show when={p.msg.content}>
                  <Kmd text={p.msg.content} attachments={p.msg.oopzAttachments} stickers={p.msg.oopzStickers} oopz={isOopz()} msgId={p.msg.id} />
                </Show>
                <For each={extraMedia()}>{(att, idx) => <ExtraOopzItem att={att} msgId={p.msg.id} slot={`extra-${idx()}`} />}</For>
              </>
            }
          >
            <InteractView imgs={p.msg.interactImgs!} fallback={<Kmd text={p.msg.content} oopz={isOopz()} msgId={p.msg.id} />} />
          </Show>
        </Match>
        <Match when={p.msg.type === Kind.IMAGE}>
          <Picture
            src={p.msg.content}
            alt={imgMeta().alt}
            name={imgMeta().name}
            size={imgMeta().size}
            width={imgMeta().width}
            height={imgMeta().height}
            sticker={p.msg.sticker}
            msgId={p.msg.id}
            slot="single"
          />
        </Match>
        <Match when={p.msg.type === Kind.CARD}><CardView content={p.msg.content} msgId={p.msg.id} /></Match>
        <Match when={p.msg.type === Kind.ITEM}><ItemView content={p.msg.content} item={p.msg.item} authorName={p.msg.name} /></Match>
        <Match when={p.msg.type === Kind.VIDEO}>
          <VideoPlayer
            url={p.msg.attachment?.url ?? p.msg.content}
            poster={p.msg.attachment?.poster}
            name={p.msg.attachment?.name}
            size={p.msg.attachment?.size}
            duration={p.msg.attachment?.duration}
            width={p.msg.attachment?.width}
            height={p.msg.attachment?.height}
            msgId={p.msg.id}
            slot="video"
          />
        </Match>
        <Match when={p.msg.type === Kind.AUDIO}>
          <AudioPlayer url={p.msg.attachment?.url ?? p.msg.content} name={p.msg.attachment?.name} size={p.msg.attachment?.size} duration={p.msg.attachment?.duration} />
        </Match>
        <Match when={p.msg.attachment?.url}>
          {(u) => (
            <div class="msg-file">
              {label(p.msg.type) + " "}
              <a class="link" href={u()} rel="noopener noreferrer" target="_blank" onClick={(e) => open(e, u())}>{p.msg.attachment!.name || "下载"}</a>
              <Show when={p.msg.attachment!.size}><span class="size">{sizeText(p.msg.attachment!.size)}</span></Show>
            </div>
          )}
        </Match>
      </Switch>
      <Show when={p.msg.embeds?.length}><EmbedView embeds={p.msg.embeds!} /></Show>
    </>
  );
}

function reactionTip(r: Reaction): string {
  if (isValidCustomEmojiId(r.id)) return r.name;
  const decoded = decodeReactionEmoji(r.id);
  const hex = oopzPuaHex(decoded);
  if (hex) return oopzPuaName(parseInt(hex, 16));
  if (hasPrivateUse(decoded)) return "表情";
  return decodeReactionEmoji(r.name || r.id);
}

function ReactionIcon(p: { r: Reaction }) {
  const [broken, setBroken] = createSignal(false);
  createEffect(on(() => p.r.id, () => setBroken(false), { defer: true }));
  const custom = () => isValidCustomEmojiId(p.r.id);
  const decoded = () => decodeReactionEmoji(p.r.id);
  const puaHex = () => (custom() ? null : oopzPuaHex(decoded()));
  const puaName = () => {
    const h = puaHex();
    return h ? oopzPuaName(parseInt(h, 16)) : "";
  };
  return (
    <Switch fallback={<span>{hasPrivateUse(decoded()) ? "[表情]" : decoded()}</span>}>
      <Match when={custom()}>
        <Show when={!broken()} fallback={<span>{p.r.name}</span>}>
          <img class="emoji" src={emojiUrl(p.r.id)} alt={p.r.name} referrerPolicy="no-referrer" onError={() => setBroken(true)} />
        </Show>
      </Match>
      <Match when={puaHex()}>
        {(hex) => (
          <Show when={!broken()} fallback={<span>[{puaName()}]</span>}>
            <img class="emoji" src={oopzEmojiUrl(hex())} alt={puaName()} referrerPolicy="no-referrer" onError={() => setBroken(true)} />
          </Show>
        )}
      </Match>
    </Switch>
  );
}

function Editor(p: { msg: Message; channelId: string; done: () => void }) {
  const [text, setText] = createSignal(p.msg.content);
  const save = async () => {
    const v = text();
    if (!v.trim()) return;
    p.done();
    await editMessage(p.channelId, p.msg.id, v);
  };
  return (
    <div class="msg-edit">
      <textarea aria-label="编辑消息" ref={(el) => queueMicrotask(() => el.focus())} value={text()} onInput={(e) => setText(e.currentTarget.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") p.done();
          else if (e.key === "Enter" && !e.shiftKey && !e.isComposing) (e.preventDefault(), void save());
        }} />
      <div class="msg-edit-tip"><button onClick={p.done}>取消</button><button onClick={() => void save()}>保存</button></div>
    </div>
  );
}

function isPlaceholderMsgName(msg: Message): boolean {
  if (!msg.name || msg.name === "未知用户") return true;
  if (!msg.avatar && msg.name === "机器人") return true;
  return !msg.avatar && msg.author.length >= 8 && msg.name === msg.author.slice(0, 8);
}

export default function MessageItem(p: { msg: Message; first: boolean }) {
  const [editing, setEditing] = createSignal(false);
  const [menu, setMenu] = createSignal<"" | "more" | "picker">("");
  const ch = () => currentMsgKey();
  const busy = () => Boolean(p.msg.pending);
  const [confirming, setConfirming] = createSignal(false);
  const remove = () => {
    if (!confirming()) return setConfirming(true);
    setMenu("");
    setConfirming(false);
    void deleteMessage(ch(), p.msg.id);
  };
  let rowRoot: HTMLDivElement | undefined;
  let reactBtn: HTMLButtonElement | undefined;
  let moreBtn: HTMLButtonElement | undefined;
  let menuBox: HTMLDivElement | undefined;
  const closeMore = (refocus: boolean) => {
    setMenu("");
    setConfirming(false);
    if (refocus) moreBtn?.focus();
  };
  const moreKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeMore(true); return; }
    if (e.key === "Tab") { closeMore(true); return; }
    const items = [...(menuBox?.querySelectorAll<HTMLButtonElement>("button") ?? [])];
    const i = items.indexOf(document.activeElement as HTMLButtonElement);
    const next = e.key === "Home" ? 0 : e.key === "End" ? items.length - 1
      : e.key === "ArrowDown" ? (i + 1) % items.length : e.key === "ArrowUp" ? (i + items.length - 1) % items.length : -1;
    if (next >= 0) { e.preventDefault(); items[next]?.focus(); }
  };
  const MoreMenu = () => {
    onMount(() => menuBox?.querySelector<HTMLButtonElement>("button")?.focus());
    const outside = (e: PointerEvent) => {
      const target = e.target as Node;
      if (!menuBox?.contains(target) && !moreBtn?.contains(target)) closeMore(false);
    };
    document.addEventListener("pointerdown", outside, true);
    onCleanup(() => document.removeEventListener("pointerdown", outside, true));
    return (
      <div class="msg-pop" ref={menuBox} role="menu" aria-label="消息操作" onKeyDown={moreKey}
        onFocusOut={(e) => { if (e.relatedTarget instanceof Node && !e.currentTarget.contains(e.relatedTarget)) closeMore(false); }}>
        <Show when={canEdit(ch(), p.msg)}>
          <button role="menuitem" onClick={() => { closeMore(false); setEditing(true); }}><Pencil size={16} />编辑</button>
        </Show>
        <Show when={canDelete(ch(), p.msg)}>
          <button class="danger" role="menuitem" onClick={remove}><Trash2 size={16} />{confirming() ? "确认删除" : "删除"}</button>
        </Show>
      </div>
    );
  };
  const [pickerPos, setPickerPos] = createSignal<Record<string, string>>({});
  const place = (el: HTMLElement) => {
    const r = el.getBoundingClientRect();
    const w = 360, h = 320, m = 8;
    const left = Math.max(m, Math.min(r.left - w - m, window.innerWidth - w - m));
    const top = Math.max(titleTop() + m, Math.min(r.top, window.innerHeight - h - m));
    setPickerPos({ left: `${left}px`, top: `${top}px` });
  };
  const openPicker = (el: HTMLElement) => {
    place(reactBtn ?? el);
    setMenu("picker");
  };
  const reflow = () => (reactBtn?.isConnected ? place(reactBtn) : setMenu(""));
  const [reactError, setReactError] = createSignal("");
  let errTimer: ReturnType<typeof setTimeout> | undefined;
  onCleanup(() => clearTimeout(errTimer));
  const react = (r: { id: string; name: string }) => {
    setMenu("");
    const wasMine = p.msg.reactions?.find((x) => x.id === r.id)?.me ?? false;
    setReactError("");
    void toggleReaction(ch(), p.msg.id, r).then((ok) => {
      if (ok || !reactFailed(ch(), p.msg.id, r.id)) return;
      setReactError(wasMine ? "取消回应失败" : "添加回应失败");
      clearTimeout(errTimer);
      errTimer = setTimeout(() => setReactError(""), 4000);
    });
  };
  const author = () => {
    const u = session.users[p.msg.author];
    const name = isPlaceholderMsgName(p.msg) ? u?.name || p.msg.name || "未知用户" : p.msg.name || u?.name || "未知用户";
    return { id: p.msg.author, online: u?.online ?? false, color: u?.color, name, avatar: p.msg.avatar || u?.avatar };
  };
  const msgPlatform = () =>
    p.msg.platform ??
    (ui.target.kind === "dm"
      ? dmPlatform(ui.target.chatId)
      : ui.target.kind === "channel"
        ? guildPlatform(p.msg.guildId ?? ui.target.guildId)
        : "kook");
  const msgGuildId = () =>
    ui.target.kind === "channel" ? (p.msg.guildId ?? ui.target.guildId) : undefined;
  const openAuthorCard = (el: HTMLElement) => {
    if (p.msg.system || !p.msg.author) return;
    const a = author();
    void openUserCard({
      userId: a.id,
      platform: msgPlatform(),
      guildId: msgGuildId(),
      anchor: anchorOf(el),
      trigger: el,
      seed: {
        id: a.id,
        displayName: a.name !== "未知用户" ? a.name : undefined,
        avatar: a.avatar,
        online: session.users[p.msg.author]?.online,
        bot: p.msg.bot,
        color: a.color,
      },
    });
  };
  const plain = () => Boolean(p.msg.system) && ui.target.kind === "channel";
  const reply = () => {
    if (!currentKey()) return;
    setUi("replies", currentKey(), {
      id: p.msg.id,
      authorId: p.msg.author,
      author: author().name,
      type: p.msg.type,
      content: p.msg.content,
      text: plainContent(p.msg.type, p.msg.content, p.msg.attachment, p.msg.item, {
        sticker: p.msg.sticker,
        oopz: p.msg.platform === "oopz",
      }),
      ...(p.msg.sticker ? { sticker: true } : {}),
      ...(p.msg.item ? { item: p.msg.item } : {}),
      ...(p.msg.platform ? { platform: p.msg.platform } : {}),
    });
  };
  return (
    <div class={`msg ${p.first && !plain() ? "first" : ""} ${plain() ? "system" : ""} ${p.msg.pending ? `pending ${p.msg.pending}` : ""}`} onKeyDown={(e) => { if (e.key === "Escape" && menu() === "more") { e.preventDefault(); closeMore(true); } }}>
      <div class="msg-wrap" ref={rowRoot} tabIndex={0} aria-label={`${author().name} ${p.msg.time}`}>
        <Show when={p.first && !plain()} fallback={
          <Show when={plain()} fallback={<span class="msg-small-time">{p.msg.short}</span>}>
            <span class="msg-system-mark" aria-hidden="true"><MessageSquare size={18} /></span>
          </Show>
        }>
          <Show when={!p.msg.system && p.msg.author} fallback={<Avatar user={author()} />}>
            <button type="button" class="msg-avatar-btn" aria-label={`查看 ${author().name} 的资料`} onClick={(e) => openAuthorCard(e.currentTarget)}>
              <Avatar user={author()} />
            </button>
          </Show>
          <div class="msg-infos">
            <Show
              when={!p.msg.system && p.msg.author}
              fallback={<span class="msg-name" style={{ color: author().color }}>{author().name}</span>}
            >
              <button type="button" class="msg-name msg-name-btn" style={{ color: author().color }} onClick={(e) => openAuthorCard(e.currentTarget)}>
                {author().name}
              </button>
            </Show>
            <Show when={p.msg.bot}><span class="bot-tag">机器人</span></Show>
            <span class="msg-time">{p.msg.time}</span>
          </div>
        </Show>
        <div class="msg-content">
          <Show when={p.msg.quote}>
            {(q) => (
              <div>
                <button class={`quote ${q().gone ? "gone" : ""}`} data-tip={q().gone ? "原消息已删除" : "跳转到原消息"} aria-label={q().gone ? "原消息已删除" : "跳转到原消息"}
                  onClick={() => ch() && void jumpTo(ch(), q().id)}>
                  <b>{q().authorId ? session.users[q().authorId!]?.name ?? q().author : q().author}</b>
                  <span>
                    {q().gone
                      ? "原消息已删除"
                      : isText(q().type) || q().type === Kind.ITEM
                        ? plainContent(q().type, q().content, undefined, q().item, {
                            sticker: q().sticker,
                            oopz: (q().platform ?? p.msg.platform) === "oopz",
                          })
                        : q().sticker && q().type === Kind.IMAGE
                          ? "[贴纸]"
                          : q().text}
                  </span>
                </button>
              </div>
            )}
          </Show>
          <Show when={editing()} fallback={<Body msg={p.msg} />}>
            <Editor msg={p.msg} channelId={ch()} done={() => { setEditing(false); queueMicrotask(() => moreBtn?.isConnected ? moreBtn.focus() : rowRoot?.focus()); }} />
          </Show>
          <Show when={p.msg.updatedAt && !editing()}><span class="msg-edited" data-tip="已编辑">已编辑</span></Show>
          <Show when={p.msg.pending}>{(s) => <span class="msg-pending">{s() === "editing" ? "保存中…" : "删除中…"}</span>}</Show>
          <Show when={p.msg.reactions?.length}>
            <div class="reactions">
              <For each={p.msg.reactions}>
                {(r) => (
                  <button class={`reaction ${r.me ? "me" : ""}`} classList={{ sending: isReacting(ch(), p.msg.id, r.id) }}
                    data-tip={reactionTip(r)} aria-label={reactionTip(r)} aria-busy={isReacting(ch(), p.msg.id, r.id)}
                    disabled={busy() || !canReact(ch()) || isReacting(ch(), p.msg.id, r.id)} onClick={() => react(r)}>
                    <ReactionIcon r={r} /><span>{r.count}</span>
                  </button>
                )}
              </For>
            </div>
          </Show>
          <Show when={reactError()}><div class="react-error" role="status">{reactError()}</div></Show>
        </div>
        <Show when={!busy() && !editing()}>
          <div class={`msg-menu ${menu() ? "open" : ""}`}>
            <Show when={canReact(ch())}>
              <button ref={reactBtn} class="icon-btn" data-tip="添加回应" aria-label="添加回应" aria-haspopup="dialog" aria-expanded={menu() === "picker"} onClick={(e) => (menu() === "picker" ? setMenu("") : openPicker(e.currentTarget))}><SmilePlus size={20} stroke-width={1.6} /></button>
            </Show>
            <button class="icon-btn" data-tip="回复" aria-label="回复" onClick={reply}><Reply size={20} stroke-width={1.6} /></button>
            <Show when={canEdit(ch(), p.msg) || canDelete(ch(), p.msg)}>
              <button ref={moreBtn} class="icon-btn" data-tip="更多" aria-label="更多" aria-haspopup="menu" aria-expanded={menu() === "more"} onClick={() => menu() === "more" ? closeMore(false) : setMenu("more")}><Ellipsis size={20} /></button>
            </Show>
            <Show when={menu() === "picker"}>
              <Portal><EmojiPicker class="react-picker" style={pickerPos()} trigger={() => reactBtn}
                purpose={{
                  use: "react",
                  guildId: ui.target.kind === "channel" ? ui.target.guildId : null,
                  platform: p.msg.platform ?? (ui.target.kind === "dm" ? dmPlatform(ui.target.chatId) : ui.target.kind === "channel" ? guildPlatform(ui.target.guildId) : undefined),
                }}
                onReflow={reflow}
                onPick={(x) => (react(reactionOf(x)), reactBtn?.focus())}
                onClose={(refocus) => (setMenu(""), refocus && reactBtn?.focus())} /></Portal>
            </Show>
            <Show when={menu() === "more"}><MoreMenu /></Show>
          </div>
        </Show>
      </div>
    </div>
  );
}
