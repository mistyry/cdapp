import { parse as parseKmd, safeUrl, toPlain, type Names } from "./kmarkdown";

export type CardTheme = "primary" | "success" | "danger" | "warning" | "info" | "secondary" | "invisible" | "none";
export type CardSize = "sm" | "lg";
export type ButtonTheme = "primary" | "success" | "danger" | "warning" | "info" | "secondary";
export type CardText = { v: string; kmd: boolean };
export type CardButton = { text: string; kmd?: boolean; theme: ButtonTheme; click: "link" | "return-val" | "other"; url: string | null };
export type CardImage = { src: string; alt: string; circle?: boolean; size?: "sm" | "lg" };
export type CardAccessory = ({ t: "image" } & CardImage) | ({ t: "button" } & CardButton);
export type CardContextItem = ({ t: "text" } & CardText) | { t: "image"; src: string; alt: string };

export type CardPart =
  | { t: "header"; v: string; kmd: boolean }
  | { t: "section"; text?: CardText; fields?: { cols: number; items: CardText[] }; mode: "left" | "right"; accessory?: CardAccessory }
  | { t: "context"; items: CardContextItem[] }
  | { t: "image"; src: string; alt: string }
  | { t: "image-group"; images: { src: string; alt: string }[] }
  | { t: "divider" }
  | { t: "file"; name: string; url: string | null; size: number }
  | { t: "audio"; title: string; cover: string | null; src: string | null; playUrl: string | null; duration: number }
  | { t: "video"; title: string; src: string | null; playUrl: string | null; poster?: string | null; width?: number; height?: number; size?: number; duration?: number }
  | { t: "countdown"; mode: "day" | "hour" | "second"; startTime: number; endTime: number }
  | { t: "actions"; buttons: CardButton[] };

export type Card = { theme: CardTheme; size: CardSize; color: string | null; parts: CardPart[]; other: boolean };

const MAX_CARDS = 10;
const MAX_PARTS = 50;
const CARD_THEMES = new Set<CardTheme>(["primary", "success", "danger", "warning", "info", "secondary", "invisible", "none"]);
const BTN_THEMES = new Set<ButtonTheme>(["primary", "success", "danger", "warning", "info", "secondary"]);
const NETEASE_COVER = /^http:\/\/(p\d+\.music\.126\.net\/.*)$/i;
const HEX_COLOR = /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})$/;
const safeSize = (v: unknown) => {
  const n = Number(v);
  return Number.isFinite(n) && n > 0 ? n : 0;
};

export function safeHttpsUrl(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const u = safeUrl(raw);
  return u && u.startsWith("https://") ? u : null;
}

export function safeImageUrl(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const u = safeUrl(raw);
  if (!u) return null;
  if (u.startsWith("https://")) return u;
  const m = NETEASE_COVER.exec(u);
  return m ? `https://${m[1]}` : null;
}

export function safeHexColor(raw: unknown): string | null {
  if (typeof raw !== "string") return null;
  const s = raw.trim();
  return HEX_COLOR.test(s) ? s : null;
}

function asText(el: unknown): CardText | null {
  if (!el || typeof el !== "object") return null;
  const r = el as Record<string, unknown>;
  if ((r.type === "kmarkdown" || r.type === "plain-text") && typeof r.content === "string") {
    return { v: r.content, kmd: r.type === "kmarkdown" };
  }
  return null;
}

function asButton(el: unknown): CardButton | null {
  if (!el || typeof el !== "object") return null;
  const r = el as Record<string, unknown>;
  if (r.type !== "button") return null;
  const parsed = typeof r.text === "string" ? { v: r.text, kmd: false } : asText(r.text);
  if (!parsed?.v) return null;
  const rawTheme = typeof r.theme === "string" ? r.theme.toLowerCase() : "secondary";
  const theme: ButtonTheme = BTN_THEMES.has(rawTheme as ButtonTheme) ? (rawTheme as ButtonTheme) : "secondary";
  const click = r.click === "link" ? "link" : r.click === "return-val" ? "return-val" : "other";
  const url = click === "link" && typeof r.value === "string" ? safeUrl(r.value) : null;
  return { text: parsed.v, ...(parsed.kmd ? { kmd: true } : {}), theme, click, url };
}

function asAccessory(el: unknown): CardAccessory | undefined {
  if (!el || typeof el !== "object") return undefined;
  const r = el as Record<string, unknown>;
  if (r.type === "image") {
    const src = safeImageUrl(r.src);
    if (!src) return undefined;
    return {
      t: "image",
      src,
      alt: typeof r.alt === "string" ? r.alt : "",
      circle: Boolean(r.circle),
      size: r.size === "sm" ? "sm" : "lg",
    };
  }
  const btn = asButton(r);
  return btn ? { t: "button", ...btn } : undefined;
}

export function parseCards(content: string): Card[] | null {
  let data: unknown;
  try {
    data = JSON.parse(content);
  } catch {
    return null;
  }
  if (!Array.isArray(data)) return null;
  const valid = data.filter((c) => c && typeof c === "object");
  const truncatedCards = valid.length > MAX_CARDS;
  const cards = valid.slice(0, MAX_CARDS).map((raw) => {
    const c = raw as Record<string, unknown>;
    const rawTheme = typeof c.theme === "string" ? c.theme.toLowerCase() : "none";
    const theme: CardTheme = CARD_THEMES.has(rawTheme as CardTheme) ? (rawTheme as CardTheme) : "secondary";
    const size: CardSize = c.size === "sm" ? "sm" : "lg";
    const card: Card = { theme, size, color: safeHexColor(c.color), parts: [], other: false };
    const add = (p: CardPart) => {
      if (card.parts.length >= MAX_PARTS) {
        card.other = true;
        return false;
      }
      card.parts.push(p);
      return true;
    };
    const addImage = (el: unknown): boolean => {
      if (!el || typeof el !== "object") return false;
      const r = el as Record<string, unknown>;
      const src = safeImageUrl(r.src);
      if (!src) return false;
      return add({ t: "image", src, alt: typeof r.alt === "string" ? r.alt : "" });
    };

    for (const mod of Array.isArray(c.modules) ? c.modules : []) {
      if (!mod || typeof mod !== "object") continue;
      const m = mod as Record<string, unknown>;
      let ok = false;
      if (m.type === "header") {
        const t = asText(m.text);
        if (t) {
          add({ t: "header", v: t.v, kmd: t.kmd });
          ok = true;
        }
      } else if (m.type === "section") {
        const mode = m.mode === "left" ? "left" : "right";
        const accessory = asAccessory(m.accessory);
        const textEl = m.text as Record<string, unknown> | undefined;
        const single = asText(textEl);
        if (single) {
          add({ t: "section", text: single, mode, ...(accessory ? { accessory } : {}) });
          ok = true;
        } else if (textEl?.type === "paragraph" && Array.isArray(textEl.fields)) {
          const items = textEl.fields.map(asText).filter((x): x is CardText => x !== null);
          const cols = Math.max(1, Math.min(3, Math.trunc(Number(textEl.cols)) || 1));
          if (items.length) {
            add({ t: "section", fields: { cols, items }, mode, ...(accessory ? { accessory } : {}) });
            ok = true;
          } else if (accessory) {
            add({ t: "section", mode, accessory });
            ok = true;
          }
        } else if (textEl?.type === "image") {
          ok = addImage(textEl);
          if (accessory) {
            add({ t: "section", mode, accessory });
            ok = true;
          }
        } else if (accessory) {
          add({ t: "section", mode, accessory });
          ok = true;
        }
      } else if (m.type === "context" && Array.isArray(m.elements)) {
        const items: CardContextItem[] = [];
        for (const el of m.elements) {
          const t = asText(el);
          if (t) items.push({ t: "text", ...t });
          else if (el && typeof el === "object" && (el as Record<string, unknown>).type === "image") {
            const img = el as Record<string, unknown>;
            const src = safeImageUrl(img.src);
            if (src) items.push({ t: "image", src, alt: typeof img.alt === "string" ? img.alt : "" });
          }
        }
        if (items.length) {
          add({ t: "context", items });
          ok = true;
        }
      } else if (m.type === "container" && Array.isArray(m.elements)) {
        for (const el of m.elements) ok = addImage(el) || ok;
      } else if (m.type === "image-group" && Array.isArray(m.elements)) {
        const images: { src: string; alt: string }[] = [];
        for (const el of m.elements) {
          if (!el || typeof el !== "object") continue;
          const r = el as Record<string, unknown>;
          const src = safeImageUrl(r.src);
          if (src) images.push({ src, alt: typeof r.alt === "string" ? r.alt : "" });
        }
        if (images.length) {
          add({ t: "image-group", images });
          ok = true;
        }
      } else if (m.type === "divider") {
        add({ t: "divider" });
        ok = true;
      } else if (m.type === "file" && typeof m.src === "string") {
        add({ t: "file", name: typeof m.title === "string" ? m.title : "", url: safeUrl(m.src), size: safeSize(m.size) });
        ok = true;
      } else if (m.type === "audio") {
        const src = typeof m.src === "string" ? safeUrl(m.src) : null;
        const playUrl = safeHttpsUrl(m.src);
        const title = typeof m.title === "string" ? m.title : "";
        const cover = safeImageUrl(m.cover);
        const duration = Number.isFinite(Number(m.duration)) && Number(m.duration) > 0 ? Number(m.duration) : 0;
        if (src || title) {
          add({ t: "audio", title, cover, src, playUrl, duration });
          ok = true;
        }
      } else if (m.type === "video") {
        const src = typeof m.src === "string" ? safeUrl(m.src) : null;
        const playUrl = safeHttpsUrl(m.src);
        const title = typeof m.title === "string" ? m.title : "";
        const poster = safeImageUrl(m.cover ?? m.poster);
        const width = safeSize(m.width) || undefined;
        const height = safeSize(m.height) || undefined;
        const fileSize = safeSize(m.size) || undefined;
        const duration = safeSize(m.duration) || undefined;
        if (src || title) {
          add({
            t: "video",
            title,
            src,
            playUrl,
            ...(poster ? { poster } : {}),
            ...(width ? { width } : {}),
            ...(height ? { height } : {}),
            ...(fileSize ? { size: fileSize } : {}),
            ...(duration ? { duration } : {}),
          });
          ok = true;
        }
      } else if (m.type === "countdown") {
        const endTime = Number(m.endTime);
        const startTime = Number(m.startTime) || 0;
        if (Number.isFinite(endTime) && endTime > 0) {
          const mode = m.mode === "hour" ? "hour" : m.mode === "second" ? "second" : "day";
          add({ t: "countdown", mode, startTime, endTime });
          ok = true;
        }
      } else if (m.type === "action-group" && Array.isArray(m.elements)) {
        const buttons = m.elements.map(asButton).filter((x): x is CardButton => x !== null);
        if (buttons.length) {
          add({ t: "actions", buttons });
          ok = true;
        }
      }
      if (!ok) card.other = true;
    }
    return card;
  });
  if (truncatedCards && cards.length) cards[cards.length - 1].other = true;
  return cards;
}

export function formatCountdown(mode: "day" | "hour" | "second", endTime: number, now = Date.now()): string {
  const diff = Math.floor((endTime - now) / 1000);
  if (diff <= 0) return "已结束";
  const pad = (n: number) => String(n).padStart(2, "0");
  if (mode === "hour") {
    const h = Math.floor(diff / 3600);
    const m = Math.floor((diff % 3600) / 60);
    const s = diff % 60;
    return `${pad(h)}:${pad(m)}:${pad(s)}`;
  }
  const d = Math.floor(diff / 86400);
  const h = Math.floor((diff % 86400) / 3600);
  const m = Math.floor((diff % 3600) / 60);
  const s = diff % 60;
  if (mode === "second") {
    return d > 0 ? `${d}天 ${pad(h)}:${pad(m)}:${pad(s)}` : `${pad(h)}:${pad(m)}:${pad(s)}`;
  }
  if (d > 0) return `${d}天 ${pad(h)}时 ${pad(m)}分`;
  if (h > 0) return `${pad(h)}时 ${pad(m)}分`;
  return `${pad(m)}分 ${pad(s)}秒`;
}

export function cardPlainText(content: string, names: Names): string {
  const parts = parseCards(content)?.flatMap((c) => c.parts) ?? [];
  const file = parts.find((p) => p.t === "file");
  if (file?.t === "file") return `[文件] ${file.name}`.trim().slice(0, 200);
  const render = (t: CardText) => (t.kmd ? toPlain(parseKmd(t.v), names) : t.v).trim();
  for (const p of parts) {
    if (p.t === "header") {
      const s = render(p);
      if (s) return `[卡片消息] ${s}`.slice(0, 200);
    } else if (p.t === "section") {
      if (p.text) {
        const s = render(p.text);
        if (s) return `[卡片消息] ${s}`.slice(0, 200);
      }
      if (p.fields?.items.length) {
        for (const item of p.fields.items) {
          const s = render(item);
          if (s) return `[卡片消息] ${s}`.slice(0, 200);
        }
      }
    } else if (p.t === "audio" && p.title.trim()) {
      return `[音频] ${p.title.trim()}`.slice(0, 200);
    } else if (p.t === "video" && p.title.trim()) {
      return `[视频] ${p.title.trim()}`.slice(0, 200);
    } else if (p.t === "context") {
      for (const x of p.items) {
        if (x.t === "text") {
          const s = render(x);
          if (s) return `[卡片消息] ${s}`.slice(0, 200);
        }
      }
    }
  }
  return "[卡片消息]";
}
