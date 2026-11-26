import { createStore } from "solid-js/store";
import { isText, Kind, parseCards, safeHttpsUrl, safeImageUrl, type OopzAttachment, type OopzSticker } from "../lib/content";
import { parse as parseKmd, safeUrl, type Block, type Inline } from "../lib/kmarkdown";
import type { Message } from "./types";

export type ViewerItem = {
  kind: "image" | "video";
  src: string;
  poster?: string | null;
  alt?: string;
  name?: string;
  size?: number;
  width?: number;
  height?: number;
  duration?: number;
  linkUrl?: string | null;
  msgId?: string;
  slot?: string;
};

type ViewerState = {
  open: boolean;
  items: ViewerItem[];
  index: number;
};

const [viewer, setViewer] = createStore<ViewerState>({
  open: false,
  items: [],
  index: 0,
});

export { viewer };

let activeAudio: { id: string; pause: () => void } | null = null;
let returnFocusEl: HTMLElement | null = null;

export function consumeReturnFocus(): HTMLElement | null {
  const el = returnFocusEl;
  returnFocusEl = null;
  return el;
}

export function activeAudioId(): string | null {
  return activeAudio?.id ?? null;
}

export function claimActiveAudio(id: string, pause: () => void) {
  if (activeAudio && activeAudio.id !== id) {
    const prev = activeAudio;
    activeAudio = { id, pause };
    prev.pause();
    return;
  }
  activeAudio = { id, pause };
}

export function releaseActiveAudio(id: string) {
  if (activeAudio?.id === id) activeAudio = null;
}

export function pauseActiveAudio() {
  if (!activeAudio) return;
  const cur = activeAudio;
  activeAudio = null;
  cur.pause();
}

export function currentViewerItem(): ViewerItem | null {
  if (!viewer.open) return null;
  return viewer.items[viewer.index] ?? null;
}

export function openViewer(items: ViewerItem[], index = 0, trigger?: HTMLElement | null): boolean {
  const valid = items.filter((item) => Boolean(item.src));
  if (!valid.length) return false;
  const clamped = Math.max(0, Math.min(Math.trunc(index) || 0, valid.length - 1));
  if (!viewer.open) {
    const active = typeof document !== "undefined" && document.activeElement instanceof HTMLElement ? document.activeElement : null;
    returnFocusEl = trigger ?? active;
  }
  if (valid[clamped]?.kind === "video") pauseActiveAudio();
  setViewer({ open: true, items: valid, index: clamped });
  return true;
}

export function closeViewer() {
  if (!viewer.open && !viewer.items.length) {
    returnFocusEl = null;
    return;
  }
  setViewer({ open: false, items: [], index: 0 });
}

export function setViewerIndex(index: number): boolean {
  if (!viewer.open || !viewer.items.length) return false;
  const next = Math.trunc(index);
  if (next < 0 || next >= viewer.items.length || next === viewer.index) return false;
  if (viewer.items[next]?.kind === "video") pauseActiveAudio();
  setViewer("index", next);
  return true;
}

export function stepViewer(delta: number): boolean {
  return setViewerIndex(viewer.index + delta);
}

function walkInlines(nodes: Inline[], visit: (node: Inline) => void) {
  for (const n of nodes) {
    if (n.t === "spl") continue;
    visit(n);
    if ("c" in n && Array.isArray(n.c)) walkInlines(n.c, visit);
  }
}

function walkBlocks(blocks: Block[], visit: (node: Inline) => void) {
  for (const b of blocks) {
    if (b.t === "p") walkInlines(b.c, visit);
    else if (b.t === "quote") walkBlocks(b.c, visit);
  }
}

export function buildKmdMediaSlots(
  blocks: Block[],
  attachments?: OopzAttachment[],
  stickers?: Record<string, OopzSticker>,
): WeakMap<Inline, string> {
  const slots = new WeakMap<Inline, string>();
  if (!attachments?.length && !stickers) return slots;
  let inlineIdx = 0;
  walkBlocks(blocks, (node) => {
    if (node.t === "img") {
      const att = attachments?.find((a) => a.fileKey === node.key && a.url);
      if (safeImageUrl(att?.url)) slots.set(node, `kmd-${inlineIdx++}`);
    } else if (node.t === "sticker") {
      const st = stickers?.[node.id];
      if (safeImageUrl(st?.url)) slots.set(node, `kmd-${inlineIdx++}`);
    }
  });
  return slots;
}

export function extraOopzMediaOf(msg: Message) {
  if (!msg.oopzAttachments?.length) return [];
  return msg.oopzAttachments.filter((a) => {
    if (!a.url) return false;
    const t = a.attachmentType.toUpperCase();
    if (t === "VIDEO" || t === "AUDIO" || t === "FILE") return true;
    if (t && t !== "IMAGE" && t !== "STICKER") return false;
    return !a.fileKey || !msg.content.includes(`(${a.fileKey})`);
  });
}

export function singleImageMeta(msg: Message) {
  const stickerHit = msg.sticker && msg.oopzStickers
    ? Object.values(msg.oopzStickers).find((s) => s.url === msg.content) ?? Object.values(msg.oopzStickers)[0]
    : undefined;
  const oopzAtt = msg.oopzAttachments?.find((a) => a.url === msg.content);
  return {
    alt: stickerHit?.name || oopzAtt?.displayName || msg.attachment?.name || undefined,
    name: oopzAtt?.displayName || msg.attachment?.name || stickerHit?.name || undefined,
    width: msg.attachment?.width ?? oopzAtt?.width ?? stickerHit?.width,
    height: msg.attachment?.height ?? oopzAtt?.height ?? stickerHit?.height,
    size: msg.attachment?.size || oopzAtt?.fileSize || undefined,
  };
}

export function collectMessageMedia(msg: Message): ViewerItem[] {
  const out: ViewerItem[] = [];
  if (isText(msg.type)) {
    if (!msg.interactImgs?.length && msg.content && (msg.oopzAttachments?.length || msg.oopzStickers)) {
      let inlineIdx = 0;
      walkBlocks(parseKmd(msg.content, { oopz: msg.platform === "oopz" }), (node) => {
        if (node.t === "img") {
          const att = msg.oopzAttachments?.find((a) => a.fileKey === node.key && a.url);
          const src = safeImageUrl(att?.url);
          if (src) {
            out.push({
              kind: "image",
              src,
              alt: att?.displayName,
              name: att?.displayName,
              width: att?.width ?? node.w,
              height: att?.height ?? node.h,
              size: att?.fileSize,
              linkUrl: att?.url ? safeUrl(att.url) : src,
              msgId: msg.id,
              slot: `kmd-${inlineIdx++}`,
            });
          }
        } else if (node.t === "sticker") {
          const st = msg.oopzStickers?.[node.id];
          const src = safeImageUrl(st?.url);
          if (src) {
            out.push({
              kind: "image",
              src,
              alt: st?.name,
              name: st?.name,
              width: st?.width,
              height: st?.height,
              linkUrl: st?.url ? safeUrl(st.url) : src,
              msgId: msg.id,
              slot: `kmd-${inlineIdx++}`,
            });
          }
        }
      });
    }
    const extras = extraOopzMediaOf(msg);
    extras.forEach((att, idx) => {
      const kind = att.attachmentType.toUpperCase();
      if (kind === "VIDEO") {
        const src = safeHttpsUrl(att.url);
        if (src) {
          out.push({
            kind: "video",
            src,
            poster: safeImageUrl(att.previewImage),
            name: att.displayName,
            size: att.fileSize,
            width: att.width,
            height: att.height,
            duration: att.duration,
            linkUrl: att.url ? safeUrl(att.url) : src,
            msgId: msg.id,
            slot: `extra-${idx}`,
          });
        }
      } else if (kind !== "AUDIO" && kind !== "FILE") {
        const src = safeImageUrl(att.url);
        if (src) {
          out.push({
            kind: "image",
            src,
            alt: att.displayName,
            name: att.displayName,
            size: att.fileSize,
            width: att.width,
            height: att.height,
            linkUrl: att.url ? safeUrl(att.url) : src,
            msgId: msg.id,
            slot: `extra-${idx}`,
          });
        }
      }
    });
    return out;
  }
  if (msg.type === Kind.IMAGE) {
    const src = safeImageUrl(msg.content);
    if (src) {
      const meta = singleImageMeta(msg);
      out.push({
        kind: "image",
        src,
        alt: meta.alt,
        name: meta.name,
        width: meta.width,
        height: meta.height,
        size: meta.size,
        linkUrl: safeUrl(msg.content) ?? src,
        msgId: msg.id,
        slot: "single",
      });
    }
    return out;
  }
  if (msg.type === Kind.VIDEO) {
    const raw = msg.attachment?.url ?? msg.content;
    const src = safeHttpsUrl(raw);
    if (src) {
      out.push({
        kind: "video",
        src,
        poster: safeImageUrl(msg.attachment?.poster),
        name: msg.attachment?.name || undefined,
        size: msg.attachment?.size || undefined,
        width: msg.attachment?.width,
        height: msg.attachment?.height,
        duration: msg.attachment?.duration,
        linkUrl: safeUrl(raw) ?? src,
        msgId: msg.id,
        slot: "video",
      });
    }
    return out;
  }
  if (msg.type === Kind.CARD) {
    const cards = parseCards(msg.content);
    cards?.forEach((card, ci) => {
      card.parts.forEach((part, pi) => {
        if (part.t === "image") {
          out.push({
            kind: "image",
            src: part.src,
            alt: part.alt || undefined,
            name: part.alt || undefined,
            linkUrl: safeUrl(part.src) ?? part.src,
            msgId: msg.id,
            slot: `card-${ci}-${pi}`,
          });
        } else if (part.t === "image-group") {
          part.images.forEach((img, gi) => {
            out.push({
              kind: "image",
              src: img.src,
              alt: img.alt || undefined,
              name: img.alt || undefined,
              linkUrl: safeUrl(img.src) ?? img.src,
              msgId: msg.id,
              slot: `card-${ci}-${pi}-${gi}`,
            });
          });
        } else if (part.t === "section" && part.accessory?.t === "image") {
          out.push({
            kind: "image",
            src: part.accessory.src,
            alt: part.accessory.alt || undefined,
            name: part.accessory.alt || undefined,
            linkUrl: safeUrl(part.accessory.src) ?? part.accessory.src,
            msgId: msg.id,
            slot: `card-${ci}-${pi}-acc`,
          });
        } else if (part.t === "video" && part.playUrl) {
          out.push({
            kind: "video",
            src: part.playUrl,
            poster: part.poster,
            name: part.title || undefined,
            width: part.width,
            height: part.height,
            size: part.size,
            duration: part.duration,
            linkUrl: part.src ?? part.playUrl,
            msgId: msg.id,
            slot: `card-${ci}-${pi}`,
          });
        }
      });
    });
  }
  return out;
}

export function collectChannelMedia(messages: Message[]): ViewerItem[] {
  const out: ViewerItem[] = [];
  for (const msg of messages) {
    const items = collectMessageMedia(msg);
    for (const item of items) out.push(item);
  }
  return out;
}

export function openChannelMedia(
  messages: Message[],
  target: { msgId?: string; slot?: string; trigger?: HTMLElement | null; fallback: ViewerItem },
): boolean {
  const list = collectChannelMedia(messages);
  let idx = -1;
  if (target.msgId && target.slot) {
    idx = list.findIndex((x) => x.msgId === target.msgId && x.slot === target.slot);
  }
  if (idx < 0 && target.msgId) {
    idx = list.findIndex((x) => x.msgId === target.msgId && x.src === target.fallback.src && x.kind === target.fallback.kind);
  }
  if (idx < 0) {
    idx = list.findIndex((x) => x.src === target.fallback.src && x.kind === target.fallback.kind);
  }
  if (idx >= 0) return openViewer(list, idx, target.trigger);
  return openViewer([target.fallback], 0, target.trigger);
}
