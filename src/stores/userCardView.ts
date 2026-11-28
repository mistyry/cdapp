import type {
  MemberActivity,
  Platform,
  UserProfileActivityDto,
  UserProfileDto,
  UserProfileRoleDto,
} from "../lib/api";

export type AnchorRect = {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
};

export type UserCardSeed = {
  id: string;
  username?: string;
  nickname?: string;
  displayName?: string;
  identifyNum?: string;
  publicId?: string;
  avatar?: string;
  online?: boolean;
  mobileOnline?: boolean;
  bot?: boolean;
  system?: boolean;
  color?: string;
  roleIds?: number[];
  activity?: MemberActivity | null;
};

export type UserCardViewInput = {
  platform: Platform;
  guildId: string | null;
  profile: UserProfileDto | null;
  seed: UserCardSeed | null;
  roles: UserProfileRoleDto[];
  isOwner: boolean;
  bannerBroken: boolean;
};

export type UserCardView = {
  username: string;
  nickname: string;
  displayName: string;
  subUsername: string;
  identifyNum: string;
  publicId: string;
  avatarUrl: string;
  bannerUrl: string;
  online: boolean;
  mobileOnline: boolean;
  bot: boolean;
  system: boolean;
  deleted: boolean;
  bio: string;
  region: string;
  joinedPlatform: string;
  joinedGuildDate: string;
  notInGuild: boolean;
  notInGuildText: string;
  displayRoles: UserProfileRoleDto[];
  nameColor: string | undefined;
  activity: UserProfileActivityDto | null;
  presenceText: string;
  hasMeta: boolean;
};

export function cleanUserText(s?: string | null): string {
  const t = s?.trim() ?? "";
  return !t || t === "未知用户" ? "" : t;
}

export function hexColor(c?: number): string | undefined {
  return c ? `#${c.toString(16).padStart(6, "0")}` : undefined;
}

export function formatDate(ms: number): string {
  const d = new Date(ms);
  if (Number.isNaN(d.getTime())) return "";
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

export function formatStartedElapsed(startedAt?: number, nowMs = Date.now()): string {
  if (!startedAt || startedAt <= 0) return "";
  const diffSec = Math.floor((nowMs - startedAt) / 1000);
  if (diffSec < 0) return "";
  if (diffSec < 60) return "不足 1 分钟";
  const mins = Math.floor(diffSec / 60);
  if (mins < 60) return `已持续 ${mins} 分钟`;
  const hours = Math.floor(mins / 60);
  const rem = mins % 60;
  return rem === 0 ? `已持续 ${hours} 小时` : `已持续 ${hours} 小时 ${rem} 分钟`;
}

export function activityTitle(a: UserProfileActivityDto): string {
  switch (a.kind) {
    case "game":
      return `正在玩 ${a.name}`;
    case "application":
      return `正在用 ${a.name}`;
    case "music":
      return `正在听 ${a.name}`;
    case "talk_room":
      return `语音房 ${a.name}`;
  }
}

export function computeUserCardPosition(
  anchor: AnchorRect,
  width: number,
  height: number,
  topInset: number,
  vw: number,
  vh: number,
): { left: number; top: number } {
  const gap = 10;
  const margin = 8;
  const minTop = topInset + margin;
  const maxLeft = Math.max(margin, vw - width - margin);
  const maxTop = Math.max(minTop, vh - height - margin);

  if (anchor.left - gap - width >= margin && anchor.right + gap + width > vw - margin) {
    return {
      left: anchor.left - gap - width,
      top: Math.max(minTop, Math.min(anchor.top, maxTop)),
    };
  }
  if (anchor.right + gap + width <= vw - margin) {
    return {
      left: anchor.right + gap,
      top: Math.max(minTop, Math.min(anchor.top, maxTop)),
    };
  }
  if (anchor.left - gap - width >= margin) {
    return {
      left: anchor.left - gap - width,
      top: Math.max(minTop, Math.min(anchor.top, maxTop)),
    };
  }
  const left = Math.max(margin, Math.min(anchor.left, maxLeft));
  const below = anchor.bottom + gap;
  const above = anchor.top - gap - height;
  const top =
    below + height <= vh - margin
      ? Math.max(minTop, below)
      : above >= minTop
        ? above
        : Math.max(minTop, Math.min(below, maxTop));
  return { left, top };
}

export function filterDisplayRoles(
  roles: UserProfileRoleDto[],
  platform: Platform,
  isOwner: boolean,
): UserProfileRoleDto[] {
  if (platform !== "oopz" || !isOwner) return roles;
  return roles.filter((r) => !(r.position >= 99_999 && r.name === "域主"));
}

export function resolveUserCardView(input: UserCardViewInput): UserCardView {
  const { platform, guildId, profile, seed, roles, isOwner, bannerBroken } = input;
  const username = cleanUserText(profile?.username) || cleanUserText(seed?.username);
  const nickname = profile ? cleanUserText(profile.nickname) : cleanUserText(seed?.nickname);
  const fallbackDisplay = cleanUserText(seed?.displayName);
  const displayName = nickname || username || fallbackDisplay || "未知用户";
  const subUsername = nickname && username && nickname !== username ? username : "";
  const identifyNum = (profile?.identifyNum || seed?.identifyNum || "").trim();
  const rawPublic = (profile?.publicId || seed?.publicId || "").trim();
  const publicId = rawPublic || (platform === "kook" && identifyNum ? `#${identifyNum}` : identifyNum);
  const avatarUrl = profile?.avatar || seed?.avatar || "";
  const bannerUrl = !bannerBroken && profile?.banner ? profile.banner : "";
  const online = profile?.online ?? seed?.online ?? false;
  const mobileOnline = Boolean(online && (profile ? profile.mobileOnline : seed?.mobileOnline));
  const bot = profile?.bot ?? seed?.bot ?? false;
  const system = profile?.system ?? seed?.system ?? false;
  const deleted = Boolean(profile?.deleted);
  const bio = profile?.bio && profile.bio.trim() ? profile.bio : "";
  const region = profile?.region?.trim() || "";
  const joinedPlatform = profile?.joinedPlatformText?.trim() || "";
  const joinedGuildDate = profile?.guild?.joinedAt ? formatDate(profile.guild.joinedAt) : "";
  const notInGuild = Boolean(guildId && profile?.guild?.inGuild === false);
  const notInGuildText = platform === "oopz" ? "不在当前域" : "不在当前服务器";
  const displayRoles = filterDisplayRoles(roles, platform, isOwner);
  const colored = roles.find((r) => Boolean(r.color));
  const nameColor =
    profile?.guild || notInGuild ? hexColor(colored?.color) : (hexColor(colored?.color) ?? seed?.color);
  const activity = !online ? null : profile ? (profile.activity ?? null) : (seed?.activity ?? null);
  const presenceText = mobileOnline ? "手机在线" : online ? "在线" : "离线";
  const hasMeta = Boolean(region || joinedPlatform || joinedGuildDate);

  return {
    username,
    nickname,
    displayName,
    subUsername,
    identifyNum,
    publicId,
    avatarUrl,
    bannerUrl,
    online,
    mobileOnline,
    bot,
    system,
    deleted,
    bio,
    region,
    joinedPlatform,
    joinedGuildDate,
    notInGuild,
    notInGuildText,
    displayRoles,
    nameColor,
    activity,
    presenceText,
    hasMeta,
  };
}
