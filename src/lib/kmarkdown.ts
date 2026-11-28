import { isOopzPuaCp, isPrivateUseCp, oopzPuaName, singleEmoji } from "./emoji";

export type FontTheme = "primary" | "success" | "danger" | "warning" | "info" | "secondary" | "body" | "tips" | "pink" | "purple";
export type ParseOptions = { oopz?: boolean };

export type Inline =
  | { t: "text"; v: string }
  | { t: "br" }
  | { t: "b" | "i" | "s" | "u" | "spl"; c: Inline[] }
  | { t: "font"; theme: FontTheme; c: Inline[] }
  | { t: "code"; v: string }
  | { t: "link"; href: string; c: Inline[] }
  | { t: "met"; id: string }
  | { t: "rol"; id: string }
  | { t: "chn"; id: string }
  | { t: "emj"; name: string; id: string }
  | { t: "oopz-emj"; hex: string; name: string }
  | { t: "img"; key: string; w?: number; h?: number }
  | { t: "sticker"; id: string };

export type Block =
  | { t: "p"; c: Inline[] }
  | { t: "pre"; lang: string; v: string }
  | { t: "quote"; c: Block[] }
  | { t: "hr" };

const FONT_THEMES = new Set<FontTheme>(["primary", "success", "danger", "warning", "info", "secondary", "body", "tips", "pink", "purple"]);

export const MAX_PARSE = 20_000;
const MAX_DEPTH = 6;
const ID = /^[A-Za-z0-9_-]{1,64}$/;
const EMOJI_ID = /^[A-Za-z0-9_-]{1,64}(\/[A-Za-z0-9_-]{1,64}){1,2}$/;
const ESCAPABLE = "\\`*_~()[]>-#+.!|{}<";

export function safeUrl(raw: string): string | null {
  const s = raw.trim();
  if (!/^https?:\/\//i.test(s)) return null;
  try {
    const u = new URL(s);
    return u.protocol === "http:" || u.protocol === "https:" ? u.href : null;
  } catch {
    return null;
  }
}

const EMOJI_BASE = typeof navigator !== "undefined" && /Windows|Android/.test(navigator.userAgent) ? "http://emoji.localhost/" : "emoji://localhost/";
export const emojiUrl = (id: string) => `${EMOJI_BASE}${id}.png`;

export function parse(src: string, opts?: ParseOptions): Block[] {
  let text = String(src ?? "").replace(/\r\n?/g, "\n");
  let tail = "";
  if (text.length > MAX_PARSE) {
    tail = text.slice(MAX_PARSE);
    text = text.slice(0, MAX_PARSE);
  }
  const blocks = parseBlocks(text.split("\n"), 0, opts);
  if (tail) {
    const last = blocks[blocks.length - 1];
    if (last?.t === "p") last.c.push({ t: "text", v: tail });
    else blocks.push({ t: "p", c: [{ t: "text", v: tail }] });
  }
  return blocks;
}

function parseBlocks(lines: string[], depth: number, opts?: ParseOptions): Block[] {
  const out: Block[] = [];
  let para: string[] = [];
  const flush = () => {
    if (para.length) out.push({ t: "p", c: inline(para.join("\n"), 0, opts) });
    para = [];
  };
  const fences: number[] = [];
  lines.forEach((l, j) => /^\s*```\s*$/.test(l) && fences.push(j));
  let fi = 0;
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const fence = /^\s*```(.*)$/.exec(line);
    if (fence) {
      const after = fence[1];
      if (after.length > 3 && after.endsWith("```")) {
        flush();
        out.push({ t: "pre", lang: "", v: after.slice(0, -3) });
        continue;
      }
      while (fi < fences.length && fences[fi] <= i) fi++;
      const close = fi < fences.length ? fences[fi] : -1;
      if (close > i) {
        flush();
        const lang = /^[\w+#.-]*$/.test(after.trim()) ? after.trim() : "";
        const body = lines.slice(i + 1, close);
        if (!lang && after.trim()) body.unshift(after);
        out.push({ t: "pre", lang, v: body.join("\n") });
        i = close;
        continue;
      }
    }
    if (depth < MAX_DEPTH && /^>\s?/.test(line)) {
      flush();
      const q: string[] = [];
      while (i < lines.length && lines[i].trim() !== "") q.push(lines[i++].replace(/^>\s?/, ""));
      i--;
      out.push({ t: "quote", c: parseBlocks(q, depth + 1, opts) });
      continue;
    }
    if (/^\s*-{3,}\s*$/.test(line)) {
      flush();
      out.push({ t: "hr" });
      continue;
    }
    para.push(line);
  }
  flush();
  return out;
}

const MAX_URL = 2048;

type Wrap = "bi" | "b" | "i" | "s" | "u" | "spl";
const PAIRS: Array<[string, Wrap]> = [["***", "bi"], ["**", "b"], ["~~", "s"], ["(ins)", "u"], ["(spl)", "spl"], ["*", "i"]];
const REFS = ["met", "rol", "chn"] as const;

export function inline(s: string, depth = 0, opts?: ParseOptions): Inline[] {
  const isOopz = Boolean(opts?.oopz);
  const out: Inline[] = [];
  let buf = "";
  const push = (n: Inline) => {
    if (buf) out.push({ t: "text", v: buf });
    buf = "";
    out.push(n);
  };
  const none = new Map<string, number>();
  const find = (tok: string, from: number) => {
    const miss = none.get(tok);
    if (miss !== undefined && from >= miss) return -1;
    const j = closeAt(s, tok, from);
    if (j < 0) none.set(tok, Math.min(miss ?? Infinity, from));
    return j;
  };
  let closes: Int32Array | null = null;
  let nlAt = -2;
  const ctx: LinkCtx = {
    find,
    closes: () => (closes ??= closeParens(s)),
    newline: (from) => {
      if (nlAt === -2 || (nlAt >= 0 && nlAt < from)) nlAt = s.indexOf("\n", from);
      return nlAt;
    },
  };

  let i = 0;
  while (i < s.length) {
    if (isOopz) {
      const cp = s.codePointAt(i);
      if (cp !== undefined && isOopzPuaCp(cp)) {
        push({ t: "oopz-emj", hex: cp.toString(16), name: oopzPuaName(cp) });
        i += cp > 0xffff ? 2 : 1;
        continue;
      }
      if (cp !== undefined && isPrivateUseCp(cp)) {
        buf += "[表情]";
        i += cp > 0xffff ? 2 : 1;
        continue;
      }
    }
    const ch = s[i];
    if (ch === "\\" && i + 1 < s.length && ESCAPABLE.includes(s[i + 1])) {
      buf += s[i + 1];
      i += 2;
      continue;
    }
    if (ch === "\n") {
      push({ t: "br" });
      i++;
      continue;
    }
    if (ch === "`") {
      const j = s.indexOf("`", i + 1);
      if (j > i + 1 && !s.slice(i + 1, j).includes("\n")) {
        push({ t: "code", v: s.slice(i + 1, j) });
        i = j + 1;
        continue;
      }
    }
    if (ch === "(") {
      let done = false;
      for (const k of REFS) {
        const tag = `(${k})`;
        if (!s.startsWith(tag, i)) continue;
        const j = find(tag, i + tag.length);
        const id = j < 0 ? "" : s.slice(i + tag.length, j);
        if (j >= 0 && ID.test(id)) {
          push({ t: k, id });
          i = j + tag.length;
          done = true;
        }
        break;
      }
      if (done) continue;
      if (s.startsWith("(emj)", i)) {
        const j = find("(emj)", i + 5);
        const m = j < 0 ? null : /^\[([^\]\s]{1,140})\]/.exec(s.slice(j + 5, j + 5 + 142));
        const name = j < 0 ? "" : s.slice(i + 5, j);
        if (m && name && name.length <= 64 && !name.includes("\n")) {
          if (EMOJI_ID.test(m[1])) push({ t: "emj", name, id: m[1] });
          else push({ t: "text", v: name });
          i = j + 5 + m[0].length;
          continue;
        }
      }
      if (s.startsWith("(font)", i)) {
        const j = find("(font)", i + 6);
        const m = j < 0 ? null : /^\[([a-zA-Z]{1,16})\]/.exec(s.slice(j + 6, j + 6 + 20));
        if (m && j > i + 6) {
          const body = s.slice(i + 6, j);
          const inner = depth < MAX_DEPTH ? inline(body, depth + 1, opts) : [{ t: "text" as const, v: body }];
          const th = m[1].toLowerCase();
          if (FONT_THEMES.has(th as FontTheme)) push({ t: "font", theme: th as FontTheme, c: inner });
          else for (const n of inner) push(n);
          i = j + 6 + m[0].length;
          continue;
        }
      }
    }
    if (isOopz && ch === "!") {
      if (s.startsWith("![IMAGE", i)) {
        const m = /^!\[IMAGE(?:w(\d{1,6})h(\d{1,6}))?\]\(([^)\s]{1,512})\)/.exec(s.slice(i, i + 540));
        if (m) {
          push({ t: "img", key: m[3], ...(m[1] && m[2] ? { w: Number(m[1]), h: Number(m[2]) } : {}) });
          i += m[0].length;
          continue;
        }
      }
      if (s.startsWith("![STICKER](", i)) {
        const m = /^!\[STICKER\]\((?:'([A-Za-z0-9_-]{1,64})'|"([A-Za-z0-9_-]{1,64})"|([A-Za-z0-9_-]{1,64}))\)/.exec(s.slice(i, i + 90));
        if (m) {
          push({ t: "sticker", id: m[1] ?? m[2] ?? m[3] });
          i += m[0].length;
          continue;
        }
      }
    }
    if (ch === "[") {
      const link = parseLink(s, i, ctx);
      if (link) {
        const inner = depth < MAX_DEPTH ? inline(link.text, depth + 1, opts) : [{ t: "text" as const, v: link.text }];
        const href = safeUrl(link.url);
        if (href) push({ t: "link", href, c: inner.length ? inner : [{ t: "text", v: href }] });
        else {
          for (const n of inner) push(n);
          buf += ` (${link.url})`;
        }
        i = link.end;
        continue;
      }
    }
    if ((ch === "h" || ch === "H") && /^https?:\/\//i.test(s.slice(i, i + 8)) && !/[\w/]/.test(s[i - 1] ?? "")) {
      let j = i;
      while (j < s.length && j - i < MAX_URL && !/[\s<>"'`\]()（）【】，。！？；：、]/.test(s[j])) j++;
      const scanned = j;
      while (j > i && /[.,;:!?*~]/.test(s[j - 1])) j--;
      const raw = s.slice(i, j);
      const href = safeUrl(raw);
      if (href) {
        push({ t: "link", href, c: [{ t: "text", v: raw }] });
        i = j;
        continue;
      }
      buf += s.slice(i, scanned);
      i = scanned;
      continue;
    }
    let wrapped = false;
    for (const [tok, t] of PAIRS) {
      if (!s.startsWith(tok, i)) continue;
      const from = i + tok.length;
      const isSpl = tok === "(spl)";
      if (from >= s.length || (!isSpl && /\s/.test(s[from])) || s.startsWith(tok, from)) {
        if (tok === "***") continue;
        break;
      }
      const j = find(tok, from);
      const body = j > from ? s.slice(from, j) : "";
      const relaxTrail = tok === "**" || tok === "***";
      const trailOk =
        j > from &&
        (isSpl
          ? body.trim().length > 0
          : !/\s/.test(s[j - 1]) || (relaxTrail && s[j - 1] !== "\n" && !body.includes("\n") && body.trim().length > 0));
      if (trailOk) {
        const inner = depth < MAX_DEPTH ? inline(body, depth + 1, opts) : [{ t: "text" as const, v: body }];
        if (t === "bi") push({ t: "b", c: [{ t: "i", c: inner }] });
        else push({ t, c: inner });
        i = j + tok.length;
        wrapped = true;
        break;
      }
      if (tok === "***") continue;
      break;
    }
    if (wrapped) continue;
    buf += ch;
    i++;
  }
  if (buf) out.push({ t: "text", v: buf });
  return out;
}

function closeAt(s: string, tok: string, from: number): number {
  let j = s.indexOf(tok, from);
  while (j >= 0) {
    let k = j - 1;
    let slashes = 0;
    while (k >= from && s[k] === "\\") (slashes++, k--);
    if (slashes % 2 === 0) return j;
    j = s.indexOf(tok, j + 1);
  }
  return -1;
}

export function closeParens(s: string): Int32Array {
  const n = s.length;
  const esc = new Uint8Array(n + 1);
  const match = new Int32Array(n).fill(-1);
  const stack: number[] = [];
  for (let k = 0; k < n; k++) {
    const c = s[k];
    if (c === "\\") { esc[k + 1] = 1; k++; continue; }
    if (c === "\n") stack.length = 0;
    else if (c === "(") stack.push(k);
    else if (c === ")" && stack.length) match[stack.pop()!] = k;
  }
  const out = new Int32Array(n + 1).fill(-1);
  for (let p = n - 1; p >= 0; p--) {
    const c = s[p];
    if (esc[p] || (c === "\\" && p + 1 < n)) out[p] = out[p + 1];
    else if (c === "\n") out[p] = -1;
    else if (c === ")") out[p] = p;
    else if (c === "(") out[p] = match[p] < 0 ? -1 : out[match[p] + 1];
    else out[p] = out[p + 1];
  }
  return out;
}

type LinkCtx = { find: (tok: string, from: number) => number; closes: () => Int32Array; newline: (from: number) => number };

function parseLink(s: string, i: number, ctx: LinkCtx) {
  const mid = ctx.find("](", i + 1);
  if (mid < 0 || mid - i > 2000) return null;
  const nl = ctx.newline(i + 1);
  if (nl >= 0 && nl < mid) return null;
  const close = ctx.closes()[mid + 2] ?? -1;
  if (close < 0 || close - mid > 4000) return null;
  const url = s.slice(mid + 2, close).replace(/\\(.)/g, (m, c: string) => (ESCAPABLE.includes(c) ? c : m));
  if (/\s/.test(url.trim()) || !url.trim()) return null;
  return { text: s.slice(i + 1, mid), url, end: close + 1 };
}

export type Names = {
  user: (id: string) => string | undefined;
  role: (id: string) => string | undefined;
  channel: (id: string) => string | undefined;
};

export function mentionLabel(n: Inline & { t: "met" | "rol" | "chn" }, names: Names): string {
  if (n.t === "met") {
    if (n.id === "all") return "@全体成员";
    if (n.id === "here") return "@在线成员";
    return `@${names.user(n.id) ?? "未知用户"}`;
  }
  if (n.t === "rol") return `@${names.role(n.id) ?? "未知角色"}`;
  return `#${names.channel(n.id) ?? "未知频道"}`;
}

export function toPlain(blocks: Block[], names: Names): string {
  const parts: string[] = [];
  const walk = (ns: Inline[]) => {
    for (const n of ns) {
      switch (n.t) {
        case "text": parts.push(n.v); break;
        case "br": parts.push(" "); break;
        case "code": parts.push(n.v); break;
        case "spl": parts.push("[隐藏内容]"); break;
        case "link": walk(n.c); break;
        case "emj": parts.push(n.name); break;
        case "oopz-emj": parts.push(`[${n.name}]`); break;
        case "img": parts.push("[图片]"); break;
        case "sticker": parts.push("[贴纸]"); break;
        case "met": case "rol": case "chn": parts.push(mentionLabel(n, names)); break;
        default: walk(n.c);
      }
    }
  };
  const block = (bs: Block[]) => {
    for (const b of bs) {
      if (b.t === "hr") continue;
      if (parts.length) parts.push(" ");
      if (b.t === "p") walk(b.c);
      else if (b.t === "pre") parts.push("[代码块]");
      else block(b.c);
    }
  };
  block(blocks);
  const text = parts.join("").replace(/\s+/g, " ").trim();
  if (!text && blocks.some((b) => b.t === "hr")) return "---";
  return text;
}

export type PhraseInline =
  | { t: "text"; v: string }
  | { t: "b" | "i" | "s" | "u"; c: PhraseInline[] }
  | { t: "font"; theme: FontTheme; c: PhraseInline[] }
  | { t: "code"; v: string }
  | { t: "met"; id: string }
  | { t: "rol"; id: string }
  | { t: "chn"; id: string }
  | { t: "emj"; name: string; id: string }
  | { t: "oopz-emj"; hex: string; name: string };

function inlinePlain(nodes: Inline[], names?: Names, preserveLines = false): string {
  let out = "";
  for (const n of nodes) {
    switch (n.t) {
      case "text": case "code": out += n.v; break;
      case "br": out += preserveLines ? "\n" : " "; break;
      case "emj": out += n.name; break;
      case "oopz-emj": out += `[${n.name}]`; break;
      case "img": out += "[图片]"; break;
      case "sticker": out += "[贴纸]"; break;
      case "met": case "rol": case "chn":
        out += names ? mentionLabel(n, names) : n.t === "chn" ? "#未知频道" : "@未知用户";
        break;
      default: out += inlinePlain(n.c, names, preserveLines);
    }
  }
  return out;
}

function toPhrase(nodes: Inline[], names?: Names, preserveLines = false): PhraseInline[] {
  const out: PhraseInline[] = [];
  for (const n of nodes) {
    switch (n.t) {
      case "text": case "code": case "emj": case "oopz-emj": case "met": case "rol": case "chn":
        out.push(n);
        break;
      case "br":
        out.push({ t: "text", v: preserveLines ? "\n" : " " });
        break;
      case "b": case "i": case "s": case "u":
        out.push({ t: n.t, c: toPhrase(n.c, names, preserveLines) });
        break;
      case "font":
        out.push({ t: "font", theme: n.theme, c: toPhrase(n.c, names, preserveLines) });
        break;
      case "link":
        out.push(...toPhrase(n.c, names, preserveLines));
        break;
      case "spl":
        out.push({ t: "text", v: inlinePlain(n.c, names, preserveLines) });
        break;
      case "img":
        out.push({ t: "text", v: "[图片]" });
        break;
      case "sticker":
        out.push({ t: "text", v: "[贴纸]" });
        break;
    }
  }
  return out;
}

export function parsePhrase(
  src: string,
  opts?: ParseOptions & { preserveLines?: boolean },
  names?: Names,
): PhraseInline[] {
  const raw = String(src ?? "").replace(/\r\n?/g, "\n");
  const text = raw.length > MAX_PARSE ? raw.slice(0, MAX_PARSE) : raw;
  const nodes = toPhrase(inline(text, 0, opts), names, Boolean(opts?.preserveLines));
  if (raw.length > MAX_PARSE) nodes.push({ t: "text", v: raw.slice(MAX_PARSE) });
  return nodes;
}

export function isJumboKmd(text: string, opts?: { jumbo?: boolean; hasMedia?: boolean; oopz?: boolean }): boolean {
  return opts?.jumbo !== false && !opts?.hasMedia && singleEmoji(text, { oopz: Boolean(opts?.oopz) });
}
