import { For, Match, Show, Switch, createEffect, createMemo, createSignal, on, type JSX } from "solid-js";
import { openUrl } from "@tauri-apps/plugin-opener";
import { emojiUrl, isJumboKmd, mentionLabel, parse, parsePhrase, type Block, type Inline, type PhraseInline } from "../../lib/kmarkdown";
import type { OopzAttachment, OopzSticker } from "../../lib/content";
import { buildKmdMediaSlots } from "../../stores/mediaViewer";
import { names, session } from "../../stores/session";
import { oopzEmojiUrl } from "../../lib/emoji";
import { Picture } from "./MediaView";

export function open(e: MouseEvent, href: string) {
  e.preventDefault();
  openUrl(href).catch(() => window.open(href, "_blank", "noopener,noreferrer"));
}

const mentionsMe = (n: Inline) =>
  n.t === "met" && (n.id === "all" || n.id === "here" || n.id === session.me?.id || n.id === session.oopz?.uid);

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

function Inlines(p: { nodes: Inline[]; media?: MediaCtx }): JSX.Element {
  return (
    <For each={p.nodes}>
      {(n, idx): JSX.Element => {
        switch (n.t) {
          case "text": return n.v;
          case "br": return <Show when={!isBlockMedia(p.nodes[idx() - 1], p.media)}><br /></Show>;
          case "b": return <strong><Inlines nodes={n.c} media={p.media} /></strong>;
          case "i": return <em><Inlines nodes={n.c} media={p.media} /></em>;
          case "s": return <s><Inlines nodes={n.c} media={p.media} /></s>;
          case "u": return <u><Inlines nodes={n.c} media={p.media} /></u>;
          case "spl": return <Spoiler><Inlines nodes={n.c} media={p.media} /></Spoiler>;
          case "font": return <span class={`kmd-font kmd-font-${n.theme}`}><Inlines nodes={n.c} media={p.media} /></span>;
          case "code": return <code>{n.v}</code>;
          case "link": return <a class="link" href={n.href} data-tip={n.href} rel="noopener noreferrer" target="_blank" onClick={(e) => open(e, n.href)}><Inlines nodes={n.c} media={p.media} /></a>;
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
          default: return <span class={`mention ${mentionsMe(n) ? "me" : ""}`} data-id={n.id}>{mentionLabel(n, names)}</span>;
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

function PhraseInlines(p: { nodes: PhraseInline[] }): JSX.Element {
  return (
    <For each={p.nodes}>
      {(n): JSX.Element => {
        switch (n.t) {
          case "text": return n.v;
          case "b": return <strong><PhraseInlines nodes={n.c} /></strong>;
          case "i": return <em><PhraseInlines nodes={n.c} /></em>;
          case "s": return <s><PhraseInlines nodes={n.c} /></s>;
          case "u": return <u><PhraseInlines nodes={n.c} /></u>;
          case "font": return <span class={`kmd-font kmd-font-${n.theme}`}><PhraseInlines nodes={n.c} /></span>;
          case "code": return <code>{n.v}</code>;
          case "emj": return <Emoji name={n.name} id={n.id} />;
          case "oopz-emj": return <OopzEmoji hex={n.hex} name={n.name} />;
          default: return <span class={`mention ${mentionsMe(n) ? "me" : ""}`} data-id={n.id}>{mentionLabel(n, names)}</span>;
        }
      }}
    </For>
  );
}

export function KmdInline(p: { text: string; oopz?: boolean }) {
  return (
    <span class="kmd-inline">
      <PhraseInlines nodes={parsePhrase(p.text, { oopz: p.oopz }, names)} />
    </span>
  );
}

export default function Kmd(p: { text: string; attachments?: OopzAttachment[]; stickers?: Record<string, OopzSticker>; oopz?: boolean; jumbo?: boolean; msgId?: string }) {
  const blocks = createMemo(() => parse(p.text, { oopz: p.oopz }));
  const slots = createMemo(() => buildKmdMediaSlots(blocks(), p.attachments, p.stickers));
  const media = (): MediaCtx | undefined => (p.attachments || p.stickers ? { attachments: p.attachments, stickers: p.stickers, msgId: p.msgId, slots: slots() } : undefined);
  return (
    <div class="kmd" classList={{ "kmd-jumbo": isJumboKmd(p.text, { jumbo: p.jumbo, hasMedia: Boolean(p.attachments?.length || p.stickers), oopz: p.oopz }) }}>
      <Blocks blocks={blocks()} media={media()} />
    </div>
  );
}
