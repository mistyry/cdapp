export type MediaSize = {
  width: number;
  height: number;
};

const KOOK_HOSTS = new Set(["img.kookapp.cn", "img.kaiheila.cn"]);
const KOOK_PATH = /^\/(?:assets|attachments|emojis)\//i;
const VARIANT_SUFFIX = /\/(?:ld|preview|icon|compressed)$/i;
const IMG_EXT = /^(.+)\.(?:png|jpe?g|gif|webp|bmp|avif)$/i;
const KOOK_SIZE_TOKEN = /(?:^|-)([A-Za-z0-9]{10})([0-9a-z]{3})([0-9a-z]{3})$/;
const MAX_KOOK_DIM = 16384;

function validPos(n: unknown): number | null {
  return typeof n === "number" && Number.isFinite(n) && n > 0 ? n : null;
}

function round2(n: number): number {
  return Math.round(n * 100) / 100;
}

export function parseKookUrlSize(url: string | null | undefined): MediaSize | null {
  if (!url) return null;
  let parsed: URL;
  try {
    parsed = new URL(url);
  } catch {
    return null;
  }
  if (parsed.protocol !== "https:" && parsed.protocol !== "http:") return null;
  if (!KOOK_HOSTS.has(parsed.hostname.toLowerCase())) return null;
  if (!KOOK_PATH.test(parsed.pathname)) return null;
  const cleanPath = parsed.pathname.replace(VARIANT_SUFFIX, "");
  const file = cleanPath.slice(cleanPath.lastIndexOf("/") + 1);
  const extMatch = IMG_EXT.exec(file);
  if (!extMatch) return null;
  const tokenMatch = KOOK_SIZE_TOKEN.exec(extMatch[1]);
  if (!tokenMatch) return null;
  const width = Number.parseInt(tokenMatch[2], 36);
  const height = Number.parseInt(tokenMatch[3], 36);
  if (!Number.isFinite(width) || !Number.isFinite(height)) return null;
  if (width < 1 || height < 1 || width > MAX_KOOK_DIM || height > MAX_KOOK_DIM) return null;
  return { width, height };
}

export function resolveMediaSize(
  width?: number,
  height?: number,
  url?: string | null,
): MediaSize | null {
  const w = validPos(width);
  const h = validPos(height);
  if (w !== null && h !== null) return { width: w, height: h };
  return parseKookUrlSize(url);
}

export function fitImageSize(
  width: number,
  height: number,
  maxWidth = 600,
  maxHeight = 300,
): MediaSize | null {
  const w = validPos(width);
  const h = validPos(height);
  const mw = validPos(maxWidth);
  const mh = validPos(maxHeight);
  if (w === null || h === null || mw === null || mh === null) return null;
  const scale = Math.min(1, mw / w, mh / h);
  return {
    width: Math.min(mw, round2(w * scale)),
    height: Math.min(mh, round2(h * scale)),
  };
}

export function fitVideoSize(
  width: number,
  height: number,
  maxSize = 400,
  maxWidth = 600,
  maxHeight = 300,
): MediaSize | null {
  const w = validPos(width);
  const h = validPos(height);
  const ms = validPos(maxSize);
  const mw = validPos(maxWidth);
  const mh = validPos(maxHeight);
  if (w === null || h === null || ms === null || mw === null || mh === null) return null;
  const baseScale = ms / Math.max(w, h);
  const w0 = w * baseScale;
  const h0 = h * baseScale;
  const clampScale = Math.min(1, mw / w0, mh / h0);
  return {
    width: Math.min(mw, round2(w0 * clampScale)),
    height: Math.min(mh, round2(h0 * clampScale)),
  };
}

export function fitCardImageSize(
  width: number,
  height: number,
  cardSize: "sm" | "lg" = "lg",
): MediaSize | null {
  const limit = cardSize === "sm" ? 276 : 436;
  return fitImageSize(width, height, limit, limit);
}

export function fitStickerSize(
  width: number,
  height: number,
  maxSize = 140,
): MediaSize | null {
  return fitImageSize(width, height, maxSize, maxSize);
}
