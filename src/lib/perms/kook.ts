import type {
  CategoryPermNode,
  ChannelCaps,
  ChannelPermNode,
  GuildAccess,
  GuildCaps,
  Overwrite,
  RestrictedBadge,
  Role,
  UserOverwrite,
} from "./types";

const TWO32 = 0x100000000;
const norm = (n: number) => (n > 0 ? Math.trunc(n) : 0);

export const bitOf = (n: number) => 2 ** n;

export const Perm = {
  ADMIN: bitOf(0),
  MANAGE_CHANNELS: bitOf(5),
  KICK: bitOf(6),
  BAN: bitOf(7),
  MANAGE_ROLES: bitOf(10),
  VIEW: bitOf(11),
  SEND: bitOf(12),
  MANAGE_MESSAGES: bitOf(13),
  UPLOAD: bitOf(14),
  VOICE_CONNECT: bitOf(15),
  VOICE_MANAGE: bitOf(16),
  MENTION_ALL: bitOf(17),
  REACT: bitOf(18),
  FREE_MIC: bitOf(22),
  SPEAK: bitOf(23),
  SERVER_DEAFEN: bitOf(24),
  SERVER_MUTE: bitOf(25),
  PLAY_MUSIC: bitOf(27),
  GOLIVE: bitOf(28),
  REPLY_POST: bitOf(29),
  VOICE_RECORD: bitOf(30),
  LAUNCH_TEAM: bitOf(31),
  MINI_GAME: bitOf(32),
} as const;

export const ALL = -1;

export function or(a: number, b: number): number {
  if (a >= 0 && b >= 0 && a < TWO32 && b < TWO32) return (a | b) >>> 0;
  const na = norm(a);
  const nb = norm(b);
  const lo = ((na >>> 0) | (nb >>> 0)) >>> 0;
  const hi = (Math.floor(na / TWO32) | Math.floor(nb / TWO32)) >>> 0;
  return hi * TWO32 + lo;
}

export function andNot(a: number, b: number): number {
  if (a >= 0 && b >= 0 && a < TWO32 && b < TWO32) return (a & ~b) >>> 0;
  const na = norm(a);
  const nb = norm(b);
  const lo = ((na >>> 0) & ~(nb >>> 0)) >>> 0;
  const hi = (Math.floor(na / TWO32) & ~Math.floor(nb / TWO32)) >>> 0;
  return hi * TWO32 + lo;
}

export function has(p: number, bit: number): boolean {
  if (p === ALL) return true;
  if (p >= 0 && bit >= 0 && p < TWO32 && bit < TWO32) {
    const b = bit >>> 0;
    return ((p & b) >>> 0) === b;
  }
  const np = norm(p);
  const nb = norm(bit);
  const bLo = nb >>> 0;
  if (((np >>> 0) & bLo) >>> 0 !== bLo) return false;
  const bHi = Math.floor(nb / TWO32) >>> 0;
  return ((Math.floor(np / TWO32) & bHi) >>> 0) === bHi;
}

type CachedAccess = {
  master: boolean;
  roles: Role[];
  myRoles: number[];
  base: number;
  myRoleSet: Set<number>;
};

const accessCache = new WeakMap<GuildAccess, CachedAccess>();

function cachedAccess(a: GuildAccess): CachedAccess {
  const hit = accessCache.get(a);
  if (hit && hit.master === a.master && hit.roles === a.roles && hit.myRoles === a.myRoles) {
    return hit;
  }
  const myRoleSet = new Set(a.myRoles);
  let base: number;
  if (a.master) {
    base = ALL;
  } else {
    const byId = new Map<number, number>();
    for (let i = 0; i < a.roles.length; i++) byId.set(a.roles[i].id, a.roles[i].permissions);
    let p = norm(byId.get(0) ?? 0);
    for (let i = 0; i < a.myRoles.length; i++) p = or(p, byId.get(a.myRoles[i]) ?? 0);
    base = has(p, Perm.ADMIN) ? ALL : p;
  }
  const entry: CachedAccess = { master: a.master, roles: a.roles, myRoles: a.myRoles, base, myRoleSet };
  accessCache.set(a, entry);
  return entry;
}

export function basePerms(a: GuildAccess): number {
  return cachedAccess(a).base;
}

export function channelPerms(a: GuildAccess, meId: string, ow: Overwrite[] = [], uow: UserOverwrite[] = []): number {
  const { base, myRoleSet } = cachedAccess(a);
  if (base === ALL) return ALL;
  let p = base;
  let eAllow = 0;
  let eDeny = 0;
  let rAllow = 0;
  let rDeny = 0;
  for (let i = 0; i < ow.length; i++) {
    const o = ow[i];
    if (o.roleId === 0) {
      eAllow = or(eAllow, o.allow);
      eDeny = or(eDeny, o.deny);
    } else if (myRoleSet.has(o.roleId)) {
      rAllow = or(rAllow, o.allow);
      rDeny = or(rDeny, o.deny);
    }
  }
  if (eDeny || eAllow) p = or(andNot(p, eDeny), eAllow);
  if (rDeny || rAllow) p = or(andNot(p, rDeny), rAllow);
  let uAllow = 0;
  let uDeny = 0;
  for (let i = 0; i < uow.length; i++) {
    const u = uow[i];
    if (u.userId === meId) {
      uAllow = or(uAllow, u.allow);
      uDeny = or(uDeny, u.deny);
    }
  }
  if (uDeny || uAllow) p = or(andNot(p, uDeny), uAllow);
  return p;
}

export const PERM_NAMES: Record<number, string> = {
  0: "管理员", 1: "管理服务器", 2: "查看管理日志", 3: "创建服务器邀请", 4: "管理邀请",
  5: "频道管理", 6: "踢出用户", 7: "加入黑名单", 8: "管理自定义表情", 9: "修改服务器昵称",
  10: "管理角色权限", 11: "查看文字与语音频道", 12: "发布消息", 13: "管理消息", 14: "上传文件",
  15: "语音连接", 16: "语音管理", 17: "提及全体成员", 18: "添加反应", 19: "跟随添加反应",
  20: "被动连接语音频道", 21: "仅使用按键说话", 22: "使用自由麦", 23: "说话",
  24: "服务器静音", 25: "服务器闭麦", 26: "修改他人昵称", 27: "播放伴奏",
  28: "屏幕分享", 29: "回复帖子", 30: "开启录音", 31: "发起组队", 32: "玩小游戏",
};

export type KookChannelPermKind = "category" | "text" | "voice" | "article";
export type KookPermGroupKey = "general" | "text" | "voice" | "article";
export type KookChannelPermItem = {
  bit: number;
  mask: number;
  name: string;
  kinds: readonly KookChannelPermKind[];
  disabledWhenAllow?: readonly number[];
};
export type KookChannelPermGroup = {
  key: KookPermGroupKey;
  title: string;
  items: readonly KookChannelPermItem[];
};

const ALL_KINDS: readonly KookChannelPermKind[] = ["category", "text", "voice", "article"];
const VOICE_KINDS: readonly KookChannelPermKind[] = ["category", "voice"];
const ARTICLE_KINDS: readonly KookChannelPermKind[] = ["category", "article"];

function item(
  bit: number,
  kinds: readonly KookChannelPermKind[],
  disabledWhenAllow?: readonly number[],
): KookChannelPermItem {
  return {
    bit,
    mask: bitOf(bit),
    name: PERM_NAMES[bit] ?? String(bit),
    kinds,
    ...(disabledWhenAllow ? { disabledWhenAllow } : {}),
  };
}

export const KOOK_CHANNEL_PERM_GROUPS: readonly KookChannelPermGroup[] = [
  {
    key: "general",
    title: "通用权限",
    items: [
      item(3, ALL_KINDS),
      item(5, ALL_KINDS),
      item(10, ALL_KINDS),
      item(11, ALL_KINDS),
    ],
  },
  {
    key: "text",
    title: "文字频道权限",
    items: [
      item(12, ALL_KINDS),
      item(13, ALL_KINDS),
      item(14, ALL_KINDS),
      item(17, ALL_KINDS),
      item(18, ALL_KINDS),
    ],
  },
  {
    key: "article",
    title: "帖子频道权限",
    items: [
      item(29, ARTICLE_KINDS),
    ],
  },
  {
    key: "voice",
    title: "语音频道权限",
    items: [
      item(15, VOICE_KINDS),
      item(16, VOICE_KINDS),
      item(20, VOICE_KINDS, [15]),
      item(22, VOICE_KINDS),
      item(23, VOICE_KINDS),
      item(24, VOICE_KINDS),
      item(25, VOICE_KINDS),
      item(27, VOICE_KINDS),
      item(28, VOICE_KINDS),
      item(30, VOICE_KINDS),
      item(31, VOICE_KINDS),
    ],
  },
];

export function kookChannelPermGroupsFor(kind: KookChannelPermKind): KookChannelPermGroup[] {
  const out: KookChannelPermGroup[] = [];
  for (const g of KOOK_CHANNEL_PERM_GROUPS) {
    const items = g.items.filter((x) => x.kinds.includes(kind));
    if (items.length) out.push({ key: g.key, title: g.title, items });
  }
  return out;
}

export type KookPermTarget = { roleId: number } | { userId: string };

export function checkKookSelfLock(
  access: GuildAccess,
  meId: string,
  overwrites: Overwrite[],
  userOverwrites: UserOverwrite[],
  target: KookPermTarget,
  nextAllow: number,
  nextDeny: number,
): boolean {
  if (basePerms(access) === ALL) return false;
  const before = channelPerms(access, meId, overwrites, userOverwrites);
  if (!has(before, Perm.MANAGE_ROLES)) return false;
  const cleanAllow = andNot(nextAllow, nextDeny);
  let nextOw = overwrites;
  let nextUow = userOverwrites;
  if ("roleId" in target) {
    let found = false;
    nextOw = overwrites.map((o) => {
      if (o.roleId !== target.roleId) return o;
      found = true;
      return { roleId: target.roleId, allow: cleanAllow, deny: nextDeny };
    });
    if (!found) nextOw = [...overwrites, { roleId: target.roleId, allow: cleanAllow, deny: nextDeny }];
  } else {
    let found = false;
    nextUow = userOverwrites.map((u) => {
      if (u.userId !== target.userId) return u;
      found = true;
      return { userId: target.userId, allow: cleanAllow, deny: nextDeny };
    });
    if (!found) nextUow = [...userOverwrites, { userId: target.userId, allow: cleanAllow, deny: nextDeny }];
  }
  const after = channelPerms(access, meId, nextOw, nextUow);
  return !has(after, Perm.MANAGE_ROLES);
}

export function kookGuildCaps(a: GuildAccess): GuildCaps {
  const p = basePerms(a);
  const ok = (bit: number) => has(p, bit);
  return {
    manageCategories: ok(Perm.MANAGE_CHANNELS),
    manageChannels: ok(Perm.MANAGE_CHANNELS),
    manageRoles: ok(Perm.MANAGE_ROLES),
    assignMemberRoles: ok(Perm.MANAGE_ROLES),
    kickMembers: ok(Perm.KICK),
    banMembers: ok(Perm.BAN),
    moveVoice: ok(Perm.VOICE_MANAGE),
    voiceMute: ok(Perm.SERVER_MUTE),
    voiceDeafen: ok(Perm.SERVER_DEAFEN),
  };
}

export function isKookChannelRestricted(node: ChannelPermNode): boolean {
  if (node.isPrivate) return true;
  const isVoice = node.type === "voice";
  return (node.overwrites ?? []).some(
    (o) => o.roleId === 0 && (has(o.deny, Perm.VIEW) || (isVoice && has(o.deny, Perm.VOICE_CONNECT))),
  );
}

export function kookChannelCaps(a: GuildAccess, meId: string, node: ChannelPermNode): ChannelCaps {
  const p = channelPerms(a, meId, node.overwrites, node.userOverwrites);
  const ok = (bit: number) => has(p, bit);
  const canView = ok(Perm.VIEW);
  const isVoice = node.type === "voice";
  const isArticle = Boolean(node.article);
  const canSend = canView && ok(Perm.SEND);
  const canConnectVoice = canView && ok(Perm.VOICE_CONNECT);
  const canSpeak = canConnectVoice && ok(Perm.SPEAK);
  const canPostArticle = canView && ok(Perm.SEND);
  const canReplyArticle = canView && ok(Perm.REPLY_POST);
  const canManage = ok(Perm.MANAGE_CHANNELS);
  const canManagePermissions = ok(Perm.MANAGE_ROLES);
  const restricted = isKookChannelRestricted(node);
  const restrictedBadge: RestrictedBadge =
    isVoice && node.password ? "password"
    : restricted ? "private"
    : !isVoice && canView && (isArticle ? !canPostArticle : !canSend) ? "readonly"
    : "none";
  return {
    canView,
    canSend,
    canUpload: canSend && ok(Perm.UPLOAD),
    canReact: canView && ok(Perm.REACT),
    canManageMessages: ok(Perm.MANAGE_MESSAGES),
    canConnectVoice,
    canSpeak,
    canVoiceManage: ok(Perm.VOICE_MANAGE),
    canServerMute: ok(Perm.SERVER_MUTE),
    canServerDeafen: ok(Perm.SERVER_DEAFEN),
    canPostArticle,
    canReplyArticle,
    canEdit: canManage,
    canDelete: canManage,
    canManagePermissions,
    canSort: has(basePerms(a), Perm.MANAGE_CHANNELS) && canManage,
    restrictedBadge,
  };
}

export function kookCategoryCaps(a: GuildAccess, meId: string, grp: CategoryPermNode): ChannelCaps {
  if (grp.loose) {
    return {
      canView: true,
      canSend: false,
      canUpload: false,
      canReact: false,
      canManageMessages: false,
      canConnectVoice: false,
      canSpeak: false,
      canVoiceManage: false,
      canServerMute: false,
      canServerDeafen: false,
      canPostArticle: false,
      canReplyArticle: false,
      canEdit: false,
      canDelete: false,
      canManagePermissions: false,
      canSort: false,
      restrictedBadge: "none",
    };
  }
  const p = channelPerms(a, meId, grp.overwrites, grp.userOverwrites);
  const ok = (bit: number) => has(p, bit);
  const canManage = ok(Perm.MANAGE_CHANNELS);
  const restricted =
    Boolean(grp.isPrivate) || (grp.overwrites ?? []).some((o) => o.roleId === 0 && has(o.deny, Perm.VIEW));
  return {
    canView: ok(Perm.VIEW),
    canSend: false,
    canUpload: false,
    canReact: false,
    canManageMessages: false,
    canConnectVoice: false,
    canSpeak: false,
    canVoiceManage: false,
    canServerMute: false,
    canServerDeafen: false,
    canPostArticle: false,
    canReplyArticle: false,
    canEdit: canManage,
    canDelete: canManage,
    canManagePermissions: ok(Perm.MANAGE_ROLES),
    canSort: has(basePerms(a), Perm.MANAGE_CHANNELS) && canManage,
    restrictedBadge: restricted ? "private" : "none",
  };
}

export type PermStep = { layer: "base" | "everyone" | "roles" | "user"; allow: number; deny: number; result: number };
export type PermCheck = {
  perms: number;
  all: boolean;
  reason: "master" | "admin" | null;
  bits: { bit: number; name: string | null; granted: boolean }[];
  steps: PermStep[];
};

const BITS = 53;
function listBits(p: number): PermCheck["bits"] {
  const known = Object.keys(PERM_NAMES).map(Number);
  const extra: number[] = [];
  for (let b = 0; b < BITS; b++) if (!(b in PERM_NAMES) && p !== ALL && has(p, bitOf(b))) extra.push(b);
  return [...known, ...extra].sort((a, b) => a - b).map((bit) => ({ bit, name: PERM_NAMES[bit] ?? null, granted: has(p, bitOf(bit)) }));
}

export function checkPerms(a: GuildAccess, meId: string, ow: Overwrite[] = [], uow: UserOverwrite[] = []): PermCheck {
  const { base, myRoleSet } = cachedAccess(a);
  if (base === ALL) {
    const reason = a.master ? "master" : "admin";
    return { perms: ALL, all: true, reason, bits: listBits(ALL), steps: [{ layer: "base", allow: 0, deny: 0, result: ALL }] };
  }
  const steps: PermStep[] = [{ layer: "base", allow: 0, deny: 0, result: base }];
  let p = base;
  const apply = (layer: PermStep["layer"], allow: number, deny: number) => {
    p = or(andNot(p, deny), allow);
    steps.push({ layer, allow, deny, result: p });
  };
  let allow = 0, deny = 0;
  for (const o of ow) if (o.roleId === 0) (allow = or(allow, o.allow), deny = or(deny, o.deny));
  apply("everyone", allow, deny);
  allow = 0; deny = 0;
  for (const o of ow) if (o.roleId !== 0 && myRoleSet.has(o.roleId)) (allow = or(allow, o.allow), deny = or(deny, o.deny));
  apply("roles", allow, deny);
  allow = 0; deny = 0;
  for (const u of uow) if (u.userId === meId) (allow = or(allow, u.allow), deny = or(deny, u.deny));
  apply("user", allow, deny);
  return { perms: p, all: false, reason: null, bits: listBits(p), steps };
}
