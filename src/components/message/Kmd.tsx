import { For, Match, Show, Switch, createEffect, createMemo, createSignal, on, type JSX } from "solid-js";
import { openUrl } from "@tauri-apps/plugin-opener";
import { emojiUrl, isJumboKmd, mentionLabel, parse, parsePhrase, type Block, type Inline, type PhraseInline } from "../../lib/kmarkdown";
import type { OopzAttachment, OopzSticker } from "../../lib/content";
import { buildKmdMediaSlots } from "../../stores/mediaViewer";
import { dmPlatform, guildPlatform, names, session } from "../../stores/session";
import { ui } from "../../stores/ui";
import { anchorOf, openUserCard } from "../../stores/userCard";
import type { Platform } from "../../lib/api";
import { oopzEmojiUrl, splitOopzPlain } from "../../lib/emoji";
import { Picture } from "./MediaView";

export function open(e: MouseEvent, href: string) {
  e.preventDefault();
  openUrl(href).catch(() => window.open(href, "_blank", "noopener,noreferrer"));
}

const mentionsMe = (n: Inline) =>
  n.t === "met" && (n.id === "all" || n.id === "here" || n.id === session.me?.id || n.id === session.oopz?.uid);

const isUserMention = (n: Inline): n is { t: "met"; id: string } =>
  n.t === "met" && n.id !== "all" && n.id !== "here";

function resolveMentionContext(oopz?: boolean): { platform: Platform; guildId?: string } {
  if (ui.target.kind === "channel") {
    const guildId = ui.target.guildId;
    return { platform: oopz ? "oopz" : guildPlatform(guildId), guildId };
  }
  if (ui.target.kind === "dm") {
    return { platform: oopz ? "oopz" : dmPlatform(ui.target.chatId) };
  }
  return { platform: oopz ? "oopz" : "kook" };
}

function MentionNode(p: { n: Inline & { t: "met" | "rol" | "chn" }; oopz?: boolean; interactive?: boolean }) {
  const label = () => mentionLabel(p.n, names);
  const clickable = () => p.interactive !== false && isUserMention(p.n);
  const onOpen = (el: HTMLElement) => {
    if (!clickable()) return;
    const ctx = resolveMentionContext(p.oopz);
    const cached = session.users[p.n.id];
    void openUserCard({
      userId: p.n.id,
      platform: ctx.platform,
      guildId: ctx.guildId,
      anchor: anchorOf(el),
      trigger: el,
      seed: cached
        ? { id: cached.id, displayName: cached.name, avatar: cached.avatar, online: cached.online, color: cached.color }
        : { id: p.n.id },
    });
  };
  return (
    <Show
      when={clickable()}
      fallback={<span class={`mention ${mentionsMe(p.n) ? "me" : ""}`} data-id={p.n.id}>{label()}</span>}
    >
      <span
        role="button"
        tabIndex={0}
        class={`mention user-mention ${mentionsMe(p.n) ? "me" : ""}`}
        data-id={p.n.id}
        onClick={(e) => {
          if (window.getSelection()?.toString()) return;
          e.stopPropagation();
          onOpen(e.currentTarget);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            e.stopPropagation();
            onOpen(e.currentTarget);
          }
        }}
      >
        {label()}
      </span>
    </Show>
  );
}

function fitNatural(img: HTMLImageElement) {
  const w = img.naturalWidth;
  if (w > 0) img.style.setProperty("--emoji-natural", `${w}px`);
}

function Emoji(p: { name: string; id: string }) {
  const [broken, setBroken] = createSignal(false);
  createEffect(on(() => p.id, () => setBroken(false), { defer: true }));
  return (
    <Switch>
      <Match when={broken()}><span class="emoji-name" data-tip={p.name}>{p.name}</span></Match>
      <Match when={!broken()}>
        <img class="emoji" src={emojiUrl(p.id)} alt={p.name} data-tip={p.name} loading="lazy" referrerPolicy="no-referrer" onError={() => setBroken(true)}
          onLoad={(e) => fitNatural(e.currentTarget)} />
      </Match>
    </Switch>
  );
}

function OopzEmoji(p: { hex: string; name: string }) {
  const [broken, setBroken] = createSignal(false);
  createEffect(on(() => p.hex, () => setBroken(false), { defer: true }));
  return (
    <Switch>
      <Match when={broken()}><span class="emoji-name" data-tip={p.name}>[{p.name}]</span></Match>
      <Match when={!broken()}>
        <img class="emoji" src={oopzEmojiUrl(p.hex)} alt={p.name} data-tip={p.name} loading="lazy" referrerPolicy="no-referrer" onError={() => setBroken(true)}
          onLoad={(e) => fitNatural(e.currentTarget)} />
      </Match>
    </Switch>
  );
}

function Spoiler(p: { children: JSX.Element }) {
  const [shown, setShown] = createSignal(false);
  return <span class={`spoiler ${shown() ? "shown" : ""}`} data-tip={shown() ? undefined : "点击显示"} role={shown() ? undefined : "button"} tabIndex={shown() ? undefined : 0} aria-label={shown() ? undefined : "显示隐藏内容"} onKeyDown={(e) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), setShown(true))} onClick={() => setShown(true)}>{p.children}</span>;
}

type MediaCtx = {
  attachments?: OopzAttachment[];
  stickers?: Record<string, OopzSticker>;
  msgId?: string;
  oopz?: boolean;
  interactiveMentions?: boolean;
  slots: WeakMap<Inline, string>;
};

function resolveAttachment(key: string, list?: OopzAttachment[]): OopzAttachment | undefined {
  return list?.find((a) => a.fileKey === key && a.url);
}

function isBlockMedia(node: Inline | undefined, media?: MediaCtx): boolean {
  if (!node) return false;
  if (node.t === "img") return Boolean(resolveAttachment(node.key, media?.attachments)?.url);
  if (node.t === "sticker") return Boolean(media?.stickers?.[node.id]?.url);
  return false;
}

function Inlines(p: { nodes: Inline[]; media?: MediaCtx; inLink?: boolean }): JSX.Element {
  return (
    <For each={p.nodes}>
      {(n, idx): JSX.Element => {
        switch (n.t) {
          case "text": return n.v;
          case "br": return <Show when={!isBlockMedia(p.nodes[idx() - 1], p.media)}><br /></Show>;
          case "b": return <strong><Inlines nodes={n.c} media={p.media} inLink={p.inLink} /></strong>;
          case "i": return <em><Inlines nodes={n.c} media={p.media} inLink={p.inLink} /></em>;
          case "s": return <s><Inlines nodes={n.c} media={p.media} inLink={p.inLink} /></s>;
          case "u": return <u><Inlines nodes={n.c} media={p.media} inLink={p.inLink} /></u>;
          case "spl": return <Spoiler><Inlines nodes={n.c} media={p.media} inLink={p.inLink} /></Spoiler>;
          case "font": return <span class={`kmd-font kmd-font-${n.theme}`}><Inlines nodes={n.c} media={p.media} inLink={p.inLink} /></span>;
          case "code": return <code>{n.v}</code>;
          case "link": return <a class="link" href={n.href} data-tip={n.href} rel="noopener noreferrer" target="_blank" onClick={(e) => open(e, n.href)}><Inlines nodes={n.c} media={p.media} inLink /></a>;
          case "emj": return <Emoji name={n.name} id={n.id} />;
          case "oopz-emj": return <OopzEmoji hex={n.hex} name={n.name} />;
          case "img":
            return (
              <Show when={resolveAttachment(n.key, p.media?.attachments)} fallback={<span class="msg-fallback">[图片]</span>}>
                {(att) => (
                  <Picture
                    src={att().url!}
                    alt={att().displayName}
                    name={att().displayName}
                    size={att().fileSize}
                    width={att().width ?? n.w}
                    height={att().height ?? n.h}
                    msgId={p.media?.msgId}
                    slot={p.media?.slots.get(n)}
                    class="kmd-img"
                  />
                )}
              </Show>
            );
          case "sticker":
            return (
              <Show when={p.media?.stickers?.[n.id]} fallback={<span class="msg-fallback">[贴纸]</span>}>
                {(st) => (
                  <Picture
                    src={st().url}
                    alt={st().name}
                    name={st().name}
                    width={st().width}
                    height={st().height}
                    sticker
                    msgId={p.media?.msgId}
                    slot={p.media?.slots.get(n)}
                    class="kmd-sticker"
                  />
                )}
              </Show>
            );
          default: return <MentionNode n={n} oopz={p.media?.oopz} interactive={!p.inLink && p.media?.interactiveMentions !== false} />;
        }
      }}
    </For>
  );
}

function Blocks(p: { blocks: Block[]; media?: MediaCtx }): JSX.Element {
  return (
    <For each={p.blocks}>
      {(b): JSX.Element => {
        if (b.t === "p") return <div class="kmd-p"><Inlines nodes={b.c} media={p.media} /></div>;
        if (b.t === "pre") return <pre class="kmd-pre"><code>{b.v}</code></pre>;
        if (b.t === "hr") return <hr class="kmd-hr" />;
        return <blockquote class="kmd-quote"><Blocks blocks={b.c} media={p.media} /></blockquote>;
      }}
    </For>
  );
}

function PhraseInlines(p: { nodes: PhraseInline[]; oopz?: boolean }): JSX.Element {
  return (
    <For each={p.nodes}>
      {(n): JSX.Element => {
        switch (n.t) {
          case "text": return n.v;
          case "b": return <strong><PhraseInlines nodes={n.c} oopz={p.oopz} /></strong>;
          case "i": return <em><PhraseInlines nodes={n.c} oopz={p.oopz} /></em>;
          case "s": return <s><PhraseInlines nodes={n.c} oopz={p.oopz} /></s>;
          case "u": return <u><PhraseInlines nodes={n.c} oopz={p.oopz} /></u>;
          case "font": return <span class={`kmd-font kmd-font-${n.theme}`}><PhraseInlines nodes={n.c} oopz={p.oopz} /></span>;
          case "code": return <code>{n.v}</code>;
          case "emj": return <Emoji name={n.name} id={n.id} />;
          case "oopz-emj": return <OopzEmoji hex={n.hex} name={n.name} />;
          default: return <MentionNode n={n} oopz={p.oopz} interactive={false} />;
        }
      }}
    </For>
  );
}

export function KmdInline(p: { text: string; oopz?: boolean; preserveLines?: boolean }) {
  return (
    <span class="kmd-inline">
      <PhraseInlines nodes={parsePhrase(p.text, { oopz: p.oopz, preserveLines: p.preserveLines }, names)} oopz={p.oopz} />
    </span>
  );
}

export function OopzBio(p: { text: string }) {
  const parts = createMemo(() => splitOopzPlain(p.text));
  return (
    <span class="oopz-plain-bio">
      <For each={parts()}>
        {(part) => (part.t === "text" ? part.v : <OopzEmoji hex={part.hex} name={part.name} />)}
      </For>
    </span>
  );
}

export default function Kmd(p: { text: string; attachments?: OopzAttachment[]; stickers?: Record<string, OopzSticker>; oopz?: boolean; jumbo?: boolean; interactiveMentions?: boolean; msgId?: string }) {
  const blocks = createMemo(() => parse(p.text, { oopz: p.oopz }));
  const slots = createMemo(() => buildKmdMediaSlots(blocks(), p.attachments, p.stickers));
  const media = (): MediaCtx => ({ attachments: p.attachments, stickers: p.stickers, msgId: p.msgId, oopz: p.oopz, interactiveMentions: p.interactiveMentions, slots: slots() });
  return (
    <div class="kmd" classList={{ "kmd-jumbo": isJumboKmd(p.text, { jumbo: p.jumbo, hasMedia: Boolean(p.attachments?.length || p.stickers), oopz: p.oopz }) }}>
      <Blocks blocks={blocks()} media={media()} />
    </div>
  );
}
