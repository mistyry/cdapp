import { safeUrl, type Names } from "./kmarkdown";
import { safeHexColor, safeHttpsUrl, safeImageUrl } from "./card";
export {
  cardPlainText, formatCountdown, parseCards, safeHexColor, safeHttpsUrl, safeImageUrl,
  type ButtonTheme, type Card, type CardAccessory, type CardButton, type CardContextItem,
  type CardImage, type CardPart, type CardSize, type CardText, type CardTheme,
} from "./card";

export const Kind = { TEXT: 1, IMAGE: 2, VIDEO: 3, FILE: 4, AUDIO: 8, KMARKDOWN: 9, CARD: 10, ITEM: 12 } as const;

export type Attachment = {
  name: string;
  url: string | null;
  size: number;
  poster?: string | null;
  width?: number;
  height?: number;
  duration?: number;
};

export type OopzAttachment = {
  fileKey: string;
  url: string | null;
  attachmentType: string;
  width?: number;
  height?: number;
  displayName?: string;
  previewImage?: string | null;
  duration?: number;
  fileSize?: number;
};

export type OopzSticker = {
  id: string;
  name: string;
  url: string;
  width?: number;
  height?: number;
};

export type ItemMeta = {
  id: string;
  name: string;
  icon: string | null;
  scenarios?: Partial<Record<"AAA" | "AAB" | "ABA" | "ABB" | "ABC", string>>;
};

export type ItemSegment =
  | { t: "text"; v: string }
  | { t: "user"; id: string; name: string }
  | { t: "item"; label: string; icon: string | null };

export type Embed =
  | { t: "link"; url: string; title: string; description: string; siteName: string; image: string | null; color: string | null }
  | { t: "bili-video"; url: string; title: string; pic: string | null; duration: number }
  | { t: "kook-invite"; url: string | null; code: string; name: string; channelName?: string; icon: string | null; onlineCount?: number; memberCount?: number; inviter: string; expired: boolean }
  | { t: "oopz-invite"; url: string | null; code: string; name: string; avatar: string | null; onlineCount?: number; memberCount?: number; expired: boolean };

const posNum = (v: unknown) => (Number.isFinite(Number(v)) && Number(v) > 0 ? Number(v) : undefined);
const nonNegInt = (v: unknown) => {
  if (v === undefined || v === null || v === "") return undefined;
  const n = Number(v);
  return Number.isFinite(n) && n >= 0 ? Math.trunc(n) : undefined;
};

export function toAttachment(a: unknown): Attachment | undefined {
  const o = Array.isArray(a) ? a[0] : a;
  if (!o || typeof o !== "object") return undefined;
  const r = o as Record<string, unknown>;
  const poster = safeImageUrl(r.poster ?? r.previewImage);
  const width = posNum(r.width);
  const height = posNum(r.height);
  const duration = posNum(r.duration);
  const size = posNum(r.size ?? r.fileSize) ?? 0;
  return {
    name: typeof r.name === "string" ? r.name : typeof r.displayName === "string" ? r.displayName : "",
    url: typeof r.url === "string" ? safeUrl(r.url) : null,
    size,
    ...(poster ? { poster } : {}),
    ...(width ? { width } : {}),
    ...(height ? { height } : {}),
    ...(duration ? { duration } : {}),
  };
}

export function parseOopzAttachments(raw: unknown): OopzAttachment[] | undefined {
  if (!Array.isArray(raw) || !raw.length) return undefined;
  const out: OopzAttachment[] = [];
  for (const el of raw) {
    if (!el || typeof el !== "object") continue;
    const r = el as Record<string, unknown>;
    const url = typeof r.url === "string" ? safeUrl(r.url) : null;
    const fileKey = typeof r.fileKey === "string" ? r.fileKey : "";
    if (!url && !fileKey) continue;
    const width = posNum(r.width);
    const height = posNum(r.height);
    const duration = posNum(r.duration);
    const fileSize = posNum(r.fileSize);
    const previewImage = safeImageUrl(r.previewImage);
    out.push({
      fileKey,
      url,
      attachmentType: typeof r.attachmentType === "string" ? r.attachmentType : typeof r.type === "string" ? r.type : "",
      ...(width ? { width } : {}),
      ...(height ? { height } : {}),
      ...(typeof r.displayName === "string" && r.displayName ? { displayName: r.displayName } : {}),
      ...(previewImage ? { previewImage } : {}),
      ...(duration ? { duration } : {}),
      ...(fileSize ? { fileSize } : {}),
    });
  }
  return out.length ? out : undefined;
}

export function parseOopzStickers(raw: unknown): Record<string, OopzSticker> | undefined {
  if (!raw || typeof raw !== "object" || Array.isArray(raw)) return undefined;
  const out: Record<string, OopzSticker> = {};
  for (const [key, val] of Object.entries(raw as Record<string, unknown>)) {
    if (!val || typeof val !== "object") continue;
    const r = val as Record<string, unknown>;
    const url = safeHttpsUrl(r.url);
    if (!url) continue;
    const id = typeof r.id === "string" && r.id ? r.id : key;
    const name = typeof r.name === "string" ? r.name : "";
    const width = posNum(r.width);
    const height = posNum(r.height);
    out[id] = { id, name, url, ...(width ? { width } : {}), ...(height ? { height } : {}) };
  }
  return Object.keys(out).length ? out : undefined;
}

const INTERACT_FILE = /^[A-Za-z0-9_-]{1,64}\.(?:png|webp|gif)$/i;
const INTERACT_HOST = "https://img.kookapp.cn/emojis/touzi/";

export function parseInteractRes(raw: unknown): string[] | undefined {
  if (!raw || typeof raw !== "object") return undefined;
  const imgs = (raw as Record<string, unknown>).result_img;
  const list = Array.isArray(imgs) ? imgs : typeof imgs === "string" ? [imgs] : [];
  const out: string[] = [];
  for (const f of list) {
    if (typeof f === "string" && INTERACT_FILE.test(f)) {
      out.push(`${INTERACT_HOST}${f}`);
      if (out.length >= 6) break;
    }
  }
  return out.length ? out : undefined;
}

const SCENARIO_KEYS = ["AAA", "AAB", "ABA", "ABB", "ABC"] as const;

type ItemPayload = { userId: string; targetId: string; itemId: string; count: number };

function parseItemPayload(content: string): ItemPayload | null {
  try {
    const parsed = JSON.parse(content);
    if (!parsed || typeof parsed !== "object") return null;
    const root = parsed as Record<string, unknown>;
    const data = root.data && typeof root.data === "object" ? (root.data as Record<string, unknown>) : root;
    const userId = data.user_id !== undefined && data.user_id !== null ? String(data.user_id) : "";
    const targetId = data.target_id !== undefined && data.target_id !== null ? String(data.target_id) : "";
    const itemId = data.item_id !== undefined && data.item_id !== null ? String(data.item_id) : "";
    const count = Math.max(1, Math.trunc(Number(data.count)) || 1);
    if (!userId && !targetId && !itemId) return null;
    return { userId, targetId, itemId, count };
  } catch {
    return null;
  }
}

export function parseItemMeta(itemPart: unknown, content: string): ItemMeta | undefined {
  const list = Array.isArray(itemPart) ? itemPart : [];
  if (!list.length) return undefined;
  const payload = parseItemPayload(content);
  const picked = (payload?.itemId ? list.find((x) => x && typeof x === "object" && String((x as Record<string, unknown>).id ?? "") === payload.itemId) : undefined) ?? list[0];
  if (!picked || typeof picked !== "object") return undefined;
  const r = picked as Record<string, unknown>;
  const scenarios: Partial<Record<(typeof SCENARIO_KEYS)[number], string>> = {};
  if (r.msg_scenarios && typeof r.msg_scenarios === "object") {
    const sc = r.msg_scenarios as Record<string, unknown>;
    for (const k of SCENARIO_KEYS) {
      if (typeof sc[k] === "string" && sc[k]) scenarios[k] = sc[k] as string;
    }
  }
  return {
    id: r.id !== undefined && r.id !== null ? String(r.id) : payload?.itemId ?? "",
    name: typeof r.name === "string" ? r.name : "",
    icon: safeHttpsUrl(r.icon),
    ...(Object.keys(scenarios).length ? { scenarios } : {}),
  };
}

const ITEM_TOKEN = /%u|%t|%c|\{%i([^}]*)\}/g;

export function renderItemMessage(
  content: string,
  item: ItemMeta | undefined,
  meId: string | undefined,
  names: Names,
  authorName?: string,
): ItemSegment[] {
  const payload = parseItemPayload(content);
  if (!payload) return [{ t: "text", v: item?.name ? `[道具] ${item.name}` : "[道具消息]" }];
  const userName = (id: string) => (id ? names.user(id) ?? (id === payload.userId && authorName ? authorName : "未知用户") : "未知用户");
  const same = !payload.targetId || payload.userId === payload.targetId;
  const key = same
    ? meId && payload.userId === meId ? "AAA" : "AAB"
    : meId && payload.userId === meId ? "ABA" : meId && payload.targetId === meId ? "ABB" : "ABC";
  const tpl = item?.scenarios?.[key];
  if (tpl) {
    const out: ItemSegment[] = [];
    let last = 0;
    for (const m of tpl.matchAll(ITEM_TOKEN)) {
      if (m.index! > last) out.push({ t: "text", v: tpl.slice(last, m.index) });
      if (m[0] === "%u") out.push({ t: "user", id: payload.userId, name: userName(payload.userId) });
      else if (m[0] === "%t") out.push({ t: "user", id: payload.targetId, name: userName(payload.targetId) });
      else if (m[0] === "%c") out.push({ t: "text", v: String(payload.count) });
      else out.push({ t: "item", label: m[1] || item?.name || "道具", icon: item?.icon ?? null });
      last = m.index! + m[0].length;
    }
    if (last < tpl.length) out.push({ t: "text", v: tpl.slice(last) });
    if (out.length) return out;
  }
  const labelText = item?.name || "道具";
  const suffix = payload.count > 1 ? ` x${payload.count}` : "";
  if (payload.userId && payload.targetId && payload.userId !== payload.targetId) {
    return [
      { t: "user", id: payload.userId, name: userName(payload.userId) },
      { t: "text", v: " 对 " },
      { t: "user", id: payload.targetId, name: userName(payload.targetId) },
      { t: "text", v: " 使用了 " },
      { t: "item", label: `${labelText}${suffix}`, icon: item?.icon ?? null },
    ];
  }
  if (payload.userId) {
    return [
      { t: "user", id: payload.userId, name: userName(payload.userId) },
      { t: "text", v: " 使用了 " },
      { t: "item", label: `${labelText}${suffix}`, icon: item?.icon ?? null },
    ];
  }
  return [{ t: "text", v: `[道具] ${labelText}` }];
}

export function itemPlainText(
  content: string,
  item: ItemMeta | undefined,
  meId: string | undefined,
  names: Names,
  authorName?: string,
): string {
  return renderItemMessage(content, item, meId, names, authorName)
    .map((s) => (s.t === "text" ? s.v : s.t === "user" ? s.name : s.label))
    .join("")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 200) || "[道具消息]";
}

const INVITE_CODE = /^[A-Za-z0-9_-]{1,32}$/;

function parseKookInviteModule(m: Record<string, unknown>): Embed | null {
  const code = typeof m.code === "string" ? m.code : "";
  const d = m.data && typeof m.data === "object" ? (m.data as Record<string, unknown>) : {};
  const name = typeof d.name === "string" ? d.name : "";
  const channelName = typeof d.channel_name === "string" && d.channel_name ? d.channel_name : undefined;
  if (!name && !code && !channelName) return null;
  const user = d.user && typeof d.user === "object" ? (d.user as Record<string, unknown>) : {};
  const expireTime = Number(m.expireTime) || 0;
  let onlineCount = nonNegInt(d.online_count);
  let memberCount = nonNegInt(d.members_count);
  if (d.type === "voice" && (onlineCount ?? 0) === 0 && (memberCount ?? 0) === 0) {
    onlineCount = undefined;
    memberCount = undefined;
  }
  return {
    t: "kook-invite",
    code,
    url: INVITE_CODE.test(code) ? `https://kook.top/${code}` : null,
    name,
    ...(channelName ? { channelName } : {}),
    icon: safeImageUrl(d.icon),
    ...(onlineCount !== undefined ? { onlineCount } : {}),
    ...(memberCount !== undefined ? { memberCount } : {}),
    inviter: typeof user.username === "string" ? user.username : "",
    expired: expireTime > 0 && expireTime < Date.now(),
  };
}

export function parseEmbeds(raw: unknown): Embed[] | undefined {
  if (!Array.isArray(raw) || !raw.length) return undefined;
  const out: Embed[] = [];
  for (const el of raw) {
    if (!el || typeof el !== "object") continue;
    const e = el as Record<string, unknown>;
    if (e.type === "link") {
      const url = typeof e.url === "string" ? safeUrl(e.url) : null;
      const title = typeof e.title === "string" ? e.title : "";
      const description = typeof e.description === "string" ? e.description : "";
      const siteName = typeof e.site_name === "string" ? e.site_name : "";
      if (url && (title || description || siteName)) {
        out.push({
          t: "link",
          url,
          title,
          description,
          siteName,
          image: safeImageUrl(e.image),
          color: safeHexColor(e.theme_color),
        });
      }
    } else if (e.type === "bili-video") {
      const url = safeUrl(typeof e.url === "string" ? e.url : typeof e.origin_url === "string" ? e.origin_url : "");
      if (url) {
        out.push({
          t: "bili-video",
          url,
          title: typeof e.title === "string" ? e.title : "",
          pic: safeImageUrl(e.pic),
          duration: Number.isFinite(Number(e.duration)) && Number(e.duration) > 0 ? Number(e.duration) : 0,
        });
      }
    } else if (e.type === "card" && Array.isArray(e.modules)) {
      for (const m of e.modules) {
        if (m && typeof m === "object" && (m as Record<string, unknown>).type === "invite") {
          const inv = parseKookInviteModule(m as Record<string, unknown>);
          if (inv) out.push(inv);
        }
      }
    } else if (e.type === "invite") {
      const inv = parseKookInviteModule(e);
      if (inv) out.push(inv);
    } else if (e.type === "oopz-invite") {
      const code = typeof e.code === "string" ? e.code : "";
      const url = typeof e.url === "string" ? safeUrl(e.url) : INVITE_CODE.test(code) ? `https://oopz.cn/i/${code}` : null;
      const name = typeof e.name === "string" ? e.name : "";
      if (name || code || url) {
        out.push({
          t: "oopz-invite",
          code,
          url,
          name,
          avatar: safeImageUrl(e.avatar),
          ...(typeof e.onlineCount === "number" ? { onlineCount: e.onlineCount } : {}),
          ...(typeof e.memberCount === "number" ? { memberCount: e.memberCount } : {}),
          expired: e.status === "INVITE_EXPIRE",
        });
      }
    }
    if (out.length >= 6) break;
  }
  return out.length ? out : undefined;
}

const LABEL: Record<number, string> = {
  [Kind.IMAGE]: "[图片]",
  [Kind.VIDEO]: "[视频]",
  [Kind.FILE]: "[文件]",
  [Kind.AUDIO]: "[语音]",
  [Kind.CARD]: "[卡片消息]",
  [Kind.ITEM]: "[道具消息]",
};

export const isText = (type: number) => type === Kind.TEXT || type === Kind.KMARKDOWN;

export function label(type: number, attachment?: Attachment, sticker?: boolean): string | null {
  if (isText(type)) return null;
  if (type === Kind.IMAGE && sticker) return "[贴纸]";
  const base = LABEL[type] ?? `[不支持的消息类型 ${type}]`;
  return attachment?.name && type !== Kind.IMAGE ? `${base} ${attachment.name}` : base;
}

export function sizeText(n: number): string {
  const v = Number.isFinite(n) && n > 0 ? n : 0;
  if (v < 1024) return `${v} B`;
  if (v < 1024 * 1024) return `${(v / 1024).toFixed(1)} KB`;
  return `${(v / 1024 / 1024).toFixed(1)} MB`;
}

export function durationText(sec: number): string {
  if (!Number.isFinite(sec) || sec <= 0) return "";
  const total = Math.round(sec);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

export function formatAudioClock(sec: number, ceilMin = false): string {
  if (!Number.isFinite(sec) || sec <= 0) return "0:00";
  const total = ceilMin ? Math.max(1, Math.round(sec)) : Math.floor(sec);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (n: number) => String(n).padStart(2, "0");
  return h > 0 ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

export function formatAudioTimes(
  current: number,
  duration: number,
  ended = false,
): { current: string; total: string } {
  const hasDur = Number.isFinite(duration) && duration > 0;
  const total = hasDur ? formatAudioClock(duration, true) : "--:--";
  if (hasDur && (ended || (Number.isFinite(current) && current > 0 && current >= duration - 0.05))) {
    return { current: total, total };
  }
  return { current: formatAudioClock(current, false), total };
}
