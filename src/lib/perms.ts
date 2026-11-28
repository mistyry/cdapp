export const Perm = {
  ADMIN: 1 << 0,
  VIEW: 1 << 11,
  SEND: 1 << 12,
  MANAGE_MESSAGES: 1 << 13,
  UPLOAD: 1 << 14,
  VOICE_CONNECT: 1 << 15,
  MENTION_ALL: 1 << 17,
  REACT: 1 << 18,
  VOICE_MANAGE: 1 << 16,
  SPEAK: 1 << 23,
  SERVER_DEAFEN: 1 << 24,
  SERVER_MUTE: 1 << 25,
  KICK: 1 << 6,
  BAN: 1 << 7,
} as const;

export const ALL = -1;

export type Role = { id: number; name: string; color: number; position: number; hoist: boolean; permissions: number };
export type GuildAccess = {
  guildId: string; ownerId: string; master: boolean; myRoles: number[]; roles: Role[];
  privateChannels?: string[]; defaultChannelId?: string;
};
export type Overwrite = { roleId: number; allow: number; deny: number };
export type UserOverwrite = { userId: string; allow: number; deny: number };

const TWO32 = 0x100000000;
const norm = (n: number) => (n > 0 ? Math.trunc(n) : 0);

function or(a: number, b: number): number {
  if (a >= 0 && b >= 0 && a < TWO32 && b < TWO32) return (a | b) >>> 0;
  const na = norm(a);
  const nb = norm(b);
  const lo = ((na >>> 0) | (nb >>> 0)) >>> 0;
  const hi = (Math.floor(na / TWO32) | Math.floor(nb / TWO32)) >>> 0;
  return hi * TWO32 + lo;
}

function andNot(a: number, b: number): number {
  if (a >= 0 && b >= 0 && a < TWO32 && b < TWO32) return (a & ~b) >>> 0;
  const na = norm(a);
  const nb = norm(b);
  const lo = ((na >>> 0) & ~(nb >>> 0)) >>> 0;
  const hi = (Math.floor(na / TWO32) & ~Math.floor(nb / TWO32)) >>> 0;
  return hi * TWO32 + lo;
}

export const bitOf = (n: number) => 2 ** n;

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
};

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
