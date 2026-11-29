import { For, Match, Show, Switch, createEffect, createMemo, createSignal, on } from "solid-js";
import CirclePlus from "lucide-solid/icons/circle-plus";
import FileText from "lucide-solid/icons/file-text";
import Image from "lucide-solid/icons/image";
import Smile from "lucide-solid/icons/face-slightly-smiling";
import Users from "lucide-solid/icons/users";
import X from "lucide-solid/icons/x";
import { accessState, canSend, cancelUpload, channelById, channelCapsOf, dmKey, dmOf, dmPlatform, guildById, guildPlatform, loadDmHistory, loadDmOlder, discard, stageFiles, submit as submitAll, unstage, loadAccess, loadGuilds, loadOopzGuilds, sendBlock, SEND_BLOCK_TEXT, jumpLatest, loadHistory, loadNewer, loadOlder, retry, selectGuild, session, verify } from "../../stores/session";
import { DM_VIEW, currentChatCode, currentKey, currentMsgKey, ui, setUi } from "../../stores/ui";
import { anchorOf, openUserCard } from "../../stores/userCard";
import MessageList from "../message/MessageList";
import EmojiInput, { type EmojiInputApi } from "../message/EmojiInput";
import EmojiPicker from "../message/EmojiPicker";
import Kmd from "../message/Kmd";
import { ArticleIcon, HomeIcon, KookHash, LockIcon, VoiceIcon } from "../common/icons";
import { MessageSkeleton } from "../common/Skeleton";
import { channelIcon } from "../../lib/channelIcon";
import { sizeText } from "../../lib/content";

export default function ChatPane() {
  const channel = createMemo(() => {
    const t = ui.target;
    if (t.kind !== "channel") return undefined;
    const hit = channelById(t.channelId);
    return hit && hit.guildId === t.guildId ? hit.channel : undefined;
  });
  const headerIcon = createMemo(() => {
    const ch = channel();
    return ch ? channelIcon(ch, channelCapsOf(ch.id)) : null;
  });
  const currentGuild = createMemo(() => guildById(ui.view));
  const channelPlatformNow = () => {
    if (ui.target.kind === "dm") return dmPlatform(ui.target.chatId);
    if (ui.target.kind === "channel") return guildPlatform(ui.target.guildId);
    return currentGuild()?.platform ?? (session.me ? "kook" : "oopz");
  };
  const sendable = () => canSend();
  const blocked = () => {
    if (ui.target.kind === "dm") return dmOf(ui.target.chatId)?.target.system ? "系统会话不能回复" : "私信会话不可用";
    const reason = sendBlock();
    return reason ? SEND_BLOCK_TEXT[reason] : SEND_BLOCK_TEXT.none;
  };
  const text = () => ui.drafts[currentKey()] ?? "";
  const reply = () => ui.replies[currentKey()];
  const clearReply = () => currentKey() && setUi("replies", currentKey(), undefined);
  const empty = () => {
    if (ui.view === DM_VIEW) return session.dmList.loaded && !session.dmList.loading && !session.dms.length ? "还没有私信" : "选择一个私信会话";
    const g = currentGuild();
    if ((g?.platform === "oopz" || (!g && !session.me && session.oopz)) && session.oopzLoadFailed) {
      return <>域列表加载失败 <button class="retry" onClick={() => void loadOopzGuilds()}>重试</button></>;
    }
    if ((!g || (g.platform ?? "kook") === "kook") && session.loadFailed) {
      return <>服务器列表加载失败 <button class="retry" onClick={() => void loadGuilds()}>重试</button></>;
    }
    if (!g) return session.guilds.length ? "" : session.oopz && !session.me ? "尚未加入任何域" : "尚未加入任何服务器";
    if (g.failed) return <>频道加载失败 <button class="retry" onClick={() => selectGuild(g.id)}>重试</button></>;
    return !g.loaded || accessState(g.id) === "loading" ? <MessageSkeleton /> : "没有可用的文字频道";
  };
  const outbox = () => session.outbox[currentMsgKey()] ?? [];
  const submit = () => {
    const key = currentKey();
    if (submitAll(ui.target, text(), reply())) {
      setUi("drafts", key, "");
      setUi("replies", key, undefined);
    }
  };
  const staged = () => ui.staged[currentKey()] ?? [];
  const [rejects, setRejects] = createSignal<string[]>([]);
  createEffect(on(currentKey, () => setRejects([]), { defer: true }));
  const [dragging, setDragging] = createSignal(false);
  const addFiles = (files: File[]) => setRejects(files.length ? stageFiles(ui.target, files) : []);
  let picker: HTMLInputElement | undefined;
  const onPaste = (e: ClipboardEvent) => {
    const files = [...(e.clipboardData?.files ?? [])];
    if (!files.length) return;
    e.preventDefault();
    addFiles(files);
  };
  const hasFiles = (e: DragEvent) => [...(e.dataTransfer?.types ?? [])].includes("Files");
  const onDragOver = (e: DragEvent) => {
    if (!hasFiles(e) || !sendable()) return;
    e.preventDefault();
    setDragging(true);
  };
  const onDrop = (e: DragEvent) => {
    setDragging(false);
    if (!hasFiles(e)) return;
    e.preventDefault();
    if (sendable()) addFiles([...(e.dataTransfer?.files ?? [])]);
  };

  let input: EmojiInputApi | undefined;
  const [picking, setPicking] = createSignal(false);
  let emojiBtn: HTMLButtonElement | undefined;
  createEffect(on(currentKey, () => setPicking(false), { defer: true }));
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      submit();
    }
    if (e.key === "Escape") clearReply();
  };

  const outboxView = () => (
    <>
              <For each={outbox()}>
                {(o) => (
                  <div class={`outgoing ${o.status}`}>
                    <Show when={o.reply}>{(q) => <div class="quote"><b>{q().author}</b><span>{q().text}</span></div>}</Show>
                    <Show when={o.file} fallback={<div class="text"><Kmd text={o.text} oopz={channelPlatformNow() === "oopz"} /></div>}>
                      {(f) => (
                        <div class="text file">
                          {f().image ? <Image size={16} /> : <FileText size={16} />} {f().name} <span class="size">{sizeText(f().size)}</span>
                          <Show when={o.status === "uploading"}>
                            <progress max={f().size} value={f().sent} />
                          </Show>
                        </div>
                      )}
                    </Show>
                    <div class="state">
                      <Switch>
                        <Match when={o.status === "uploading"}>
                          上传中 {o.file && o.file.size ? Math.floor((o.file.sent / o.file.size) * 100) : 0}%
                          <button onClick={() => cancelUpload(o.channelId, o.localId)}>取消</button>
                        </Match>
                        <Match when={o.status === "sending"}>发送中</Match>
                        <Match when={o.status === "failed"}>
                          {o.file && !o.file.url ? "上传失败" : "发送失败"}{o.error ? `：${o.error}` : ""}
                          <button onClick={() => retry(o.channelId, o.localId)}>重试</button>
                          <button disabled={!o.file && Boolean(text())} onClick={() => discard(o.channelId, o.localId, true)}>编辑</button>
                          <button onClick={() => discard(o.channelId, o.localId, false)}>删除</button>
                        </Match>
                        <Match when={o.status === "uncertain"}>
                          {o.error || "无法确认发送结果"}
                          <button onClick={() => verify(o.channelId, o.localId)}>核对</button>
                          <button disabled={!o.file && Boolean(text())} onClick={() => discard(o.channelId, o.localId, true)}>取回编辑</button>
                          <button onClick={() => discard(o.channelId, o.localId, false)}>忽略</button>
                        </Match>
                      </Switch>
                    </div>
                  </div>
                )}
              </For>
    </>
  );

  const composer = (placeholder: () => string) => (
    <div class="send-ctrl">
      <Show when={reply()}>
        {(r) => (
          <div class="reply-bar">
            <span>回复 <b>{r().author}</b>：{r().text}</span>
            <button class="icon-btn" data-tip="取消回复" aria-label="取消回复" onClick={clearReply}><X size={16} /></button>
          </div>
        )}
      </Show>
      <Show when={staged().length || rejects().length}>
        <div class="staged">
          <For each={staged()}>
            {(f) => (
              <span class="chip">
                {f.image ? <Image size={14} /> : <FileText size={14} />} {f.name} <span class="size">{sizeText(f.size)}</span>
                <button class="icon-btn" data-tip="移除" aria-label="移除" onClick={() => unstage(currentKey(), f.id)}><X size={14} /></button>
              </span>
            )}
          </For>
          <For each={rejects()}>{(r) => <span class="reject">{r}</span>}</For>
        </div>
      </Show>
      <Show when={ui.target.kind === "channel" && sendBlock() === "failed"}>
        <div class="reply-bar"><span>无法确认发送权限</span><button class="retry" onClick={() => ui.target.kind === "channel" && loadAccess(ui.target.guildId)}>重试</button></div>
      </Show>
      <Show when={ui.target.kind === "channel" && sendBlock() === "voice" && Boolean(text()) && !reply()}>
        <div class="reply-bar" role="status"><span>{SEND_BLOCK_TEXT.voice}</span></div>
      </Show>
      <div class="send-wrap">
        <div class="left">
          <button ref={emojiBtn} class={`icon-btn ${picking() ? "on" : ""}`} data-tip="表情" aria-label="表情" aria-haspopup="dialog" aria-expanded={picking()}
            disabled={!sendable()} onClick={() => setPicking((v) => !v)}><Smile size={22} stroke-width={1.6} /></button>
        </div>
        <Show when={picking() && sendable()}>
          <EmojiPicker class="composer-picker" trigger={() => emojiBtn}
            purpose={{ use: "send", guildId: ui.target.kind === "channel" ? ui.target.guildId : null, platform: channelPlatformNow() }}
            onPick={(x) => input?.insert(x)}
            onClose={(refocus) => { setPicking(false); if (refocus) emojiBtn?.focus(); }} />
        </Show>
        <EmojiInput
          ref={(a) => (input = a)}
          disabled={!sendable()}
          placeholder={sendable() ? placeholder() : blocked()}
          value={text()}
          onInput={(v) => currentKey() && setUi("drafts", currentKey(), v)}
          onKeyDown={onKey}
          onPaste={onPaste}
        />
        <div class="right">
          <input ref={picker} type="file" multiple accept={channelPlatformNow() === "oopz" ? "image/png,image/jpeg,image/gif,image/webp" : undefined} hidden onChange={(e) => { addFiles([...(e.currentTarget.files ?? [])]); e.currentTarget.value = ""; }} />
          <button class="icon-btn" data-tip={channelPlatformNow() === "oopz" ? "上传图片" : "上传文件"} aria-label={channelPlatformNow() === "oopz" ? "上传图片" : "上传文件"} disabled={!sendable()} onClick={() => picker?.click()}><CirclePlus size={22} stroke-width={1.6} /></button>
        </div>
      </div>
    </div>
  );

  const dmView = (code: string) => {
    const d = () => dmOf(code)?.target;
    const name = () => (d() ? d()!.nickname || d()!.username || "未知用户" : "私信");
    const openDmTargetCard = (el: HTMLElement) => {
      const target = d();
      if (!target?.id) return;
      const plat = dmPlatform(code);
      void openUserCard({
        userId: target.id,
        platform: plat,
        anchor: anchorOf(el),
        trigger: el,
        fromDmHeader: true,
        seed: {
          id: target.id,
          username: target.username,
          nickname: target.nickname,
          identifyNum: target.identifyNum,
          publicId: plat === "oopz" ? target.identifyNum : target.identifyNum ? `#${target.identifyNum}` : "",
          avatar: target.avatar,
          online: target.online,
          mobileOnline: target.online && Boolean(target.mobileOnline),
          bot: target.bot,
          system: target.system,
        },
      });
    };
    return (
      <>
        <header class="room-header">
          <Show when={d()?.id} fallback={<span class="title">{name()}</span>}>
            <button type="button" class="title dm-header-user" aria-label={`查看 ${name()} 的资料`} onClick={(e) => openDmTargetCard(e.currentTarget)}>
              {name()}
            </button>
          </Show>
          <Show when={dmOf(code)}>{(chat) => <span class="platform-tag">{(chat().platform ?? "kook") === "oopz" ? "OOPZ" : "KOOK"}</span>}</Show>
          <Show when={d()?.identifyNum}><span class="topic">#{d()!.identifyNum}</span></Show>
        </header>
        <MessageList
          messages={session.messages[dmKey(code)] ?? []}
          history={session.history[dmKey(code)]}
          onOlder={() => loadDmOlder(code)}
          onRetry={() => loadDmHistory(code)}
          dm
          onNewer={() => {}}
          onLatest={() => {}}
          focus={session.focus?.channelId === dmKey(code) ? session.focus : null}
          footerKey={outbox().length}
          footer={outboxView()}
        />
        {composer(() => `给 ${name()} 发私信`)}
      </>
    );
  };

  return (
    <main class={`chat ${dragging() ? "dropping" : ""}`} onDragOver={onDragOver} onDragLeave={(e) => e.currentTarget === e.target && setDragging(false)} onDrop={onDrop}>
      <Show when={channel()} fallback={<Show when={currentChatCode()} keyed fallback={<div class="chat-empty">{empty()}</div>}>{dmView}</Show>}>
        {(c) => (
          <>
            <header class="room-header">
              <span class="hash">
                {headerIcon()?.home ? <HomeIcon restricted={headerIcon()!.restricted} />
                  : headerIcon()?.base === "article" ? <ArticleIcon restricted={headerIcon()!.restricted} />
                  : headerIcon()?.lock ? <LockIcon restricted={headerIcon()!.restricted} />
                  : headerIcon()?.base === "voice" ? <VoiceIcon restricted={headerIcon()!.restricted} />
                  : <KookHash restricted={Boolean(headerIcon()?.restricted)} />}
              </span>
              <span class="title">{c().name}</span>
              <span class="topic" />
              <div class="tools">
                <button class={`icon-btn ${ui.showMembers ? "on" : ""}`} data-tip="成员列表" aria-label="成员列表" aria-pressed={ui.showMembers} onClick={() => setUi("showMembers", (v) => !v)}>
                  <Users size={20} />
                </button>
              </div>
            </header>
            <Show when={c().id} keyed>
              {(id) => (
                <MessageList
                  messages={session.messages[id] ?? []}
                  history={session.history[id]}
                  onOlder={() => loadOlder(id)}
                  onRetry={() => loadHistory(id)}
                  onNewer={() => loadNewer(id)}
                  onLatest={() => jumpLatest(id)}
                  focus={session.focus?.channelId === id ? session.focus : null}
                  footerKey={outbox().length}
                  footer={<>
                    {outboxView()}
                  </>}
                />
              )}
            </Show>
            {composer(() => (c().type === "voice" ? `给 ${c().name} 发消息` : `给 #${c().name} 发消息`))}
          </>
        )}
      </Show>
    </main>
  );
}
