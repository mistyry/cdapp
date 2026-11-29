import type { ChannelDto, LiveInfo, Raw } from "../../lib/api";
import type { Channel, Group, Message, Quote, Reaction, User, VoiceUser } from "../types";
import { parse as parseKmd, toPlain, type Names } from "../../lib/kmarkdown";
import {
  cardPlainText, isText, itemPlainText, Kind, label, parseCards, parseEmbeds,
  parseInteractRes, parseItemMeta, parseOopzAttachments, parseOopzStickers, toAttachment,
} from "../../lib/content";
import { channelById, session, setSession } from "./state";

export function toUser(r: Raw | undefined): User {
  return {
    id: String(r?.id ?? ""),
    name: r?.nickname || r?.username || "未知用户",
    tag: r?.identify_num ? String(r.identify_num) : undefined,
    avatar: r?.avatar || undefined,
    online: r?.online ?? true,
    ...(r?.pid ? { pid: String(r.pid) } : {}),
    ...(r?.commonId ? { commonId: String(r.commonId) } : {}),
  };
}

function isPlaceholderUser(u: User): boolean {
  if (!u.name || u.name === "未知用户") return true;
  if (!u.avatar && u.name === "机器人") return true;
  return !u.avatar && u.id.length >= 8 && u.name === u.id.slice(0, 8);
}

export function remember(u: User) {
  if (!u.id) return;
  const cur = session.users[u.id];
  if (!cur) {
    setSession("users", u.id, u);
    return;
  }
  const upgradeName = isPlaceholderUser(cur) && !isPlaceholderUser(u);
  const fillAvatar = Boolean(u.avatar && !cur.avatar);
  if (upgradeName || fillAvatar) {
    setSession("users", u.id, {
      ...cur,
      ...(upgradeName ? { name: u.name } : {}),
      ...(fillAvatar ? { avatar: u.avatar } : {}),
      ...(u.tag && !cur.tag ? { tag: u.tag } : {}),
      ...(u.pid && !cur.pid ? { pid: u.pid } : {}),
      ...(u.commonId && !cur.commonId ? { commonId: u.commonId } : {}),
    });
  }
}

export function parseMsgType(a: unknown, b: unknown, fallback: number = Kind.TEXT): number {
  for (const v of [a, b]) {
    if (v === undefined || v === null || v === "") continue;
    const n = Number(v);
    if (Number.isFinite(n)) return n;
  }
  return fallback;
}

export const pad = (n: number) => String(n).padStart(2, "0");
export function stamp(ms: number) {
  const d = new Date(ms);
  const today = new Date().toDateString() === d.toDateString();
  const short = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  const day = today ? "今天" : `${d.getFullYear()}/${d.getMonth() + 1}/${d.getDate()}`;
  return { time: `${day} ${short}`, short };
}

export const names: Names = {
  user: (id) => session.users[id]?.name,
  role: (id) => {
    for (const a of Object.values(session.access)) {
      const r = a.data?.roles.find((x) => String(x.id) === id);
      if (r) return r.name;
    }
    return session.refs.roles[id];
  },
  channel: (id) => channelById(id)?.channel.name ?? session.refs.channels[id],
};

export function plainContent(
  type: number,
  content: string,
  attachment?: Message["attachment"],
  item?: Message["item"],
  opts?: { sticker?: boolean; oopz?: boolean },
): string {
  if (type === Kind.CARD) return cardPlainText(content, names);
  if (type === Kind.ITEM) return itemPlainText(content, item, session.me?.id, names);
  const l = label(type, attachment, opts?.sticker);
  if (l) return l;
  return toPlain(parseKmd(content.slice(0, 2000), { oopz: opts?.oopz }), names);
}

export function rememberRefs(k: Raw | undefined) {
  if (!k || typeof k !== "object") return;
  for (const u of Array.isArray(k.mention_part) ? k.mention_part : []) {
    const display = u?.nickname || u?.username;
    if (u?.id && display) remember({ id: String(u.id), name: String(display), avatar: u.avatar || undefined, online: true });
  }
  for (const r of Array.isArray(k.mention_role_part) ? k.mention_role_part : []) {
    if (r?.role_id !== undefined && r.name && !session.refs.roles[String(r.role_id)]) setSession("refs", "roles", String(r.role_id), String(r.name));
  }
  for (const c of Array.isArray(k.channel_part) ? k.channel_part : []) {
    if (c?.id && c.name && !session.refs.channels[String(c.id)]) setSession("refs", "channels", String(c.id), String(c.name));
  }
}

export function applyMessageExtras(msg: Message, extra: Raw) {
  rememberRefs(extra.kmarkdown);
  if (msg.type === Kind.FILE && parseCards(msg.content)?.length) msg.type = Kind.CARD;
  if (msg.type === Kind.IMAGE && !msg.content && typeof extra.attachments?.url === "string") {
    msg.content = extra.attachments.url;
  }
  if (!isText(msg.type)) msg.attachment = toAttachment(extra.attachments);
  if (extra.author?.bot) msg.bot = true;
  if (extra.sticker) msg.sticker = true;
  const oopzAttachments = parseOopzAttachments(extra.oopzAttachments);
  if (oopzAttachments) msg.oopzAttachments = oopzAttachments;
  const oopzStickers = parseOopzStickers(extra.oopzStickers);
  if (oopzStickers) msg.oopzStickers = oopzStickers;
  if (msg.type === Kind.ITEM) {
    const item = parseItemMeta(extra.kmarkdown?.item_part, msg.content);
    if (item) msg.item = item;
  }
  const embeds = parseEmbeds(extra.embeds);
  if (embeds) msg.embeds = embeds;
  const interactImgs = parseInteractRes(extra.interact_res);
  if (interactImgs) msg.interactImgs = interactImgs;
}

export function toQuote(q: Raw | undefined | null, platformHint?: Message["platform"]): Quote | undefined {
  if (!q || typeof q !== "object") return undefined;
  const author = toUser(q.author);
  if (author.id) remember(author);
  rememberRefs(q.kmarkdown);
  let type = parseMsgType(q.type, undefined, Kind.KMARKDOWN);
  const content = String(q.content ?? "");
  if (type === Kind.FILE && parseCards(content)?.length) type = Kind.CARD;
  const id = q.rong_id ?? q.msg_id;
  const sticker = Boolean(q.sticker);
  const platform = q.platform === "oopz" ? "oopz" : q.platform === "kook" ? "kook" : platformHint;
  const item = type === Kind.ITEM ? parseItemMeta(q.kmarkdown?.item_part, content) : undefined;
  return {
    id: id ? String(id) : undefined,
    authorId: author.id || undefined,
    author: author.name,
    type,
    content,
    text: plainContent(type, content, toAttachment(q.attachments), item, { sticker, oopz: platform === "oopz" }),
    ...(sticker ? { sticker: true } : {}),
    ...(item ? { item } : {}),
    ...(platform ? { platform } : {}),
  };
}

export function toMessage(r: Raw): Message {
  const author = toUser(r.author);
  remember(author);
  rememberRefs(r.kmarkdown);
  const createAt = Number(r.create_at ?? r.msg_timestamp ?? Date.now());
  let type = parseMsgType(r.type, undefined, Kind.TEXT);
  const rawContent = String(r.content ?? "");
  if (type === Kind.FILE && parseCards(rawContent)?.length) type = Kind.CARD;
  const content = type === Kind.IMAGE && !rawContent && r.attachments?.url ? String(r.attachments.url) : rawContent;
  const platform = r.platform === "oopz" ? "oopz" : r.platform === "kook" ? "kook" : undefined;
  const guildId = r.guild_id ? String(r.guild_id) : r.guildId ? String(r.guildId) : undefined;
  const rawTimestamp = r.raw_timestamp ? String(r.raw_timestamp) : r.rawTimestamp ? String(r.rawTimestamp) : undefined;
  const oopzAttachments = parseOopzAttachments(r.oopzAttachments);
  const oopzStickers = parseOopzStickers(r.oopzStickers);
  const item = type === Kind.ITEM ? parseItemMeta(r.kmarkdown?.item_part, content) : undefined;
  const embeds = parseEmbeds(r.embeds);
  const interactImgs = parseInteractRes(r.interact_res);
  return {
    id: String(r.rong_id ?? r.msg_id ?? r.id),
    rongId: r.rong_id,
    author: author.id,
    name: author.name,
    avatar: author.avatar,
    system: Boolean(r.author?.is_sys) || undefined,
    ...(r.author?.bot ? { bot: true } : {}),
    ...(r.sticker ? { sticker: true } : {}),
    createAt,
    ...stamp(createAt),
    type,
    content,
    quote: toQuote(r.quote, platform),
    attachment: isText(type) ? undefined : toAttachment(r.attachments),
    updatedAt: Number(r.updated_at) > 0 ? Number(r.updated_at) : undefined,
    reactions: toReactions(r.reactions),
    ...(platform ? { platform } : {}),
    ...(guildId ? { guildId } : {}),
    ...(rawTimestamp ? { rawTimestamp } : {}),
    ...(oopzAttachments ? { oopzAttachments } : {}),
    ...(oopzStickers ? { oopzStickers } : {}),
    ...(item ? { item } : {}),
    ...(embeds ? { embeds } : {}),
    ...(interactImgs ? { interactImgs } : {}),
  };
}

export function toReactions(list: unknown): Reaction[] | undefined {
  if (!Array.isArray(list)) return undefined;
  const out: Reaction[] = [];
  for (const r of list) {
    const id = r?.emoji?.id;
    const count = Number(r?.count ?? 0);
    if (!id || !(count > 0)) continue;
    out.push({ id: String(id), name: String(r.emoji.name ?? id), count, me: Boolean(r.me), users: {} });
  }
  return out.length ? out : undefined;
}

export function toChannel(c: ChannelDto): Channel {
  const unknownName = c.rawKind ? "未知频道" : `未知频道（类型 ${c.rawType}）`;
  const fallback = c.kind === "article" ? "未命名帖子频道" : c.kind === "unknown" || c.kind === "radio" ? unknownName : "未命名频道";
  return {
    id: c.id,
    name: c.name || fallback,
    type: c.kind === "text" || c.kind === "voice" ? c.kind : "unknown",
    radio: c.kind === "radio" || undefined,
    article: c.kind === "article" || undefined,
    parentId: c.parentId ?? null,
    level: c.level,
    home: c.home || undefined,
    temp: c.temp || undefined,
    secret: c.secret || undefined,
    rawKind: c.rawKind || undefined,
    limit: c.limit || undefined,
    topic: c.topic || undefined,
    slowMode: c.slowMode || undefined,
    slowModeReply: c.slowModeReply || undefined,
    voiceQuality: c.voiceQuality || undefined,
    defaultLayout: c.defaultLayout || undefined,
    sortOrder: c.sortOrder || undefined,
    isPrivate: c.isPrivate || undefined,
    oopzAccess: c.oopzAccess,
    overwrites: c.overwrites ?? [],
    userOverwrites: c.userOverwrites ?? [],
    password: c.hasPassword || undefined,
    sync: c.permissionSync || undefined,
    users: c.kind === "voice" ? voiceUsers(c.users ?? []) : undefined,
    preview: c.kind === "text" ? c.preview || undefined : undefined,
  };
}

export function voiceUsers(list: Raw[]): VoiceUser[] {
  const out: VoiceUser[] = [];
  for (const u of list) {
    const id = String(u?.id ?? "");
    if (!id || out.some((x) => x.id === id)) continue;
    const user: VoiceUser = toUser({
      id,
      nickname: u.nickname,
      username: u.username,
      identify_num: u.identifyNum ?? u.identify_num,
      avatar: u.avatar,
      pid: u.pid,
      commonId: u.commonId,
    });
    const live = u.live ?? toLive(u.live_info);
    if (live) user.live = live;
    out.push(user);
  }
  return out;
}

export function toLive(r: Raw | null | undefined): LiveInfo | undefined {
  if (!r?.in_live) return undefined;
  const n = (v: unknown) => (Number.isFinite(Number(v)) ? Number(v) : 0);
  return {
    resolution: n(r.resolution), frameRate: n(r.frame_rate), startTime: n(r.live_start_time),
    audienceCount: n(r.audience_count), audienceLimit: n(r.audience_limit),
  };
}

function channelDtoBucket(c: ChannelDto): number {
  if (c.kind === "text" || c.kind === "article") return 0;
  if (c.kind === "voice") return 1;
  return 2;
}

export function toGroups(list: ChannelDto[]): Group[] {
  const byLevel = (a: ChannelDto, b: ChannelDto) => a.level - b.level;
  const byChannel = (a: ChannelDto, b: ChannelDto) =>
    channelDtoBucket(a) - channelDtoBucket(b) || a.level - b.level;
  const cats = new Map<string, ChannelDto>();
  const categories: ChannelDto[] = [];
  const childrenByParent = new Map<string, ChannelDto[]>();
  for (const c of list) {
    if (c.kind === "category") {
      cats.set(c.id, c);
      categories.push(c);
    }
  }
  const loose: ChannelDto[] = [];
  for (const c of list) {
    if (c.kind === "category") continue;
    if (!c.parentId || !cats.has(c.parentId)) {
      loose.push(c);
    } else {
      let arr = childrenByParent.get(c.parentId);
      if (!arr) {
        arr = [];
        childrenByParent.set(c.parentId, arr);
      }
      arr.push(c);
    }
  }
  loose.sort(byChannel);
  categories.sort(byLevel);
  const groups: Group[] = [];
  if (loose.length) {
    groups.push({ id: "_0", name: "", loose: true, channels: loose.map(toChannel) });
  }
  for (const r of categories) {
    const children = (childrenByParent.get(r.id) ?? []).sort(byChannel);
    groups.push({
      id: r.id,
      name: r.name,
      level: r.level,
      overwrites: r.overwrites ?? [],
      userOverwrites: r.userOverwrites ?? [],
      sync: r.permissionSync || undefined,
      isPrivate: r.isPrivate || undefined,
      channels: children.map(toChannel),
    });
  }
  return groups;
}

export function parse(s: unknown): Raw | null {
  if (typeof s !== "string") return (s as Raw) ?? null;
  try {
    return JSON.parse(s);
  } catch {
    return null;
  }
}
