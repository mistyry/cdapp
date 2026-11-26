import { For, Match, Show, Switch, createSignal, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import Ellipsis from "lucide-solid/icons/ellipsis";
import MessageSquare from "lucide-solid/icons/message-square";
import Pencil from "lucide-solid/icons/pencil";
import Reply from "lucide-solid/icons/reply";
import SmilePlus from "lucide-solid/icons/face-slightly-smiling-plus";
import Trash2 from "lucide-solid/icons/trash";
import type { Message, Reaction } from "../../stores/types";
import { emojiUrl, safeUrl } from "../../lib/kmarkdown";
import { Kind, isText, label, parseCards, sizeText } from "../../lib/content";
import { canDelete, canEdit, canReact, deleteMessage, dmPlatform, editMessage, guildPlatform, isReacting, reactFailed, jumpTo, plainContent, session, toggleReaction } from "../../stores/session";
import { currentKey, currentMsgKey, setUi } from "../../stores/ui";
import Avatar from "../common/Avatar";
import Kmd, { open } from "./Kmd";
import EmojiPicker from "./EmojiPicker";
import { reactionOf } from "../../lib/emoji";
import { ui } from "../../stores/ui";
import { titleTop } from "../../stores/window";

function Picture(p: { src: string; alt?: string }) {
  const [broken, setBroken] = createSignal(false);
  const url = () => safeUrl(p.src);
  return (
    <Show when={url() && !broken()} fallback={
      <div class="msg-broken">
        图片无法显示{p.alt ? `：${p.alt}` : ""}
        <Show when={url()}>{(u) => <a class="link" href={u()} rel="noopener noreferrer" onClick={(e) => open(e, u())}>打开原图</a>}</Show>
      </div>
    }>
      <img class="msg-image" src={url()!} alt={p.alt ?? ""} loading="lazy" referrerPolicy="no-referrer" onError={() => setBroken(true)} />
    </Show>
  );
}

function Cards(p: { content: string }) {
  const cards = () => parseCards(p.content);
  return (
    <Show when={cards()?.length} fallback={<div class="msg-fallback">[卡片消息]</div>}>
      <For each={cards()!}>
        {(c) => (
          <div class="msg-card">
            <For each={c.parts}>
              {(part) => (
                <Switch>
                  <Match when={part.t === "image" && part}>{(x) => <Picture src={x().src} alt={x().alt} />}</Match>
                  <Match when={part.t === "file" && part}>
                    {(x) => (
                      <div class="msg-file">
                        {"[文件] "}
                        <Show when={x().url} fallback={<span>{x().name || "文件"}</span>}>
                          {(u) => <a class="link" href={u()} rel="noopener noreferrer" onClick={(e) => open(e, u())}>{x().name || "下载"}</a>}
                        </Show>
                        <Show when={x().size}><span class="size">{sizeText(x().size)}</span></Show>
                      </div>
                    )}
                  </Match>
                  <Match when={part.t === "header" && part}>{(x) => <div class="card-header">{x().v}</div>}</Match>
                  <Match when={part.t === "text" && part}>{(x) => (x().kmd ? <Kmd text={x().v} /> : <div class="kmd-p">{x().v}</div>)}</Match>
                </Switch>
              )}
            </For>
            <Show when={c.other || !c.parts.length}><div class="msg-fallback">[卡片消息中有暂不支持显示的内容]</div></Show>
          </div>
        )}
      </For>
    </Show>
  );
}

function Body(p: { msg: Message }) {
  return (
    <Switch fallback={<div class="msg-fallback">{label(p.msg.type, p.msg.attachment)}</div>}>
      <Match when={isText(p.msg.type)}><Kmd text={p.msg.content} /></Match>
      <Match when={p.msg.type === Kind.IMAGE}><Picture src={p.msg.content} /></Match>
      <Match when={p.msg.type === Kind.CARD}><Cards content={p.msg.content} /></Match>
      <Match when={p.msg.attachment?.url}>
        {(u) => (
          <div class="msg-file">
            {label(p.msg.type) + " "}
            <a class="link" href={u()} rel="noopener noreferrer" onClick={(e) => open(e, u())}>{p.msg.attachment!.name || "下载"}</a>
            <Show when={p.msg.attachment!.size}><span class="size">{sizeText(p.msg.attachment!.size)}</span></Show>
          </div>
        )}
      </Match>
    </Switch>
  );
}

function ReactionIcon(p: { r: Reaction }) {
  const [broken, setBroken] = createSignal(false);
  return (
    <Show when={p.r.id.includes("/") && !broken()} fallback={<span>{p.r.id.includes("/") ? p.r.name : p.r.id}</span>}>
      <img class="emoji" src={emojiUrl(p.r.id)} alt={p.r.name} referrerPolicy="no-referrer" onError={() => setBroken(true)} />
    </Show>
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
    return { id: p.msg.author, online: u?.online ?? false, color: u?.color, name: p.msg.name || u?.name || "未知用户", avatar: p.msg.avatar ?? u?.avatar };
  };
  const plain = () => Boolean(p.msg.system) && ui.target.kind === "channel";
  const reply = () => {
    if (!currentKey()) return;
    setUi("replies", currentKey(), {
      id: p.msg.id, authorId: p.msg.author, author: author().name, type: p.msg.type, content: p.msg.content,
      text: plainContent(p.msg.type, p.msg.content, p.msg.attachment),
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
          <Avatar user={author()} />
          <div class="msg-infos">
            <span class="msg-name" style={{ color: author().color }}>{author().name}</span>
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
                  <span>{q().gone ? "原消息已删除" : isText(q().type) ? plainContent(q().type, q().content) : q().text}</span>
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
                    data-tip={r.name} aria-label={r.name} aria-busy={isReacting(ch(), p.msg.id, r.id)}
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
