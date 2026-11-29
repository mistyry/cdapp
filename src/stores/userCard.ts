import { createStore } from "solid-js/store";
import {
  api,
  errorText,
  type Platform,
  type UserProfileDto,
  type UserProfileRoleDto,
} from "../lib/api";
import type { Role } from "../lib/perms";
import {
  platformGen,
  platformMeId,
  platformMeUser,
  scopedPlatform,
  session,
} from "./session/state";
import { ui } from "./ui";
import { cleanUserText, hexColor, type AnchorRect, type UserCardSeed } from "./userCardView";

export { cleanUserText, type AnchorRect, type UserCardSeed };

export const USER_CARD_TTL_MS = 30_000;

export type OpenUserCardInput = {
  userId: string;
  platform: Platform;
  guildId?: string | null;
  anchor: AnchorRect;
  trigger?: HTMLElement | null;
  seed?: Partial<UserCardSeed>;
  fromDmHeader?: boolean;
};

type UserCardState = {
  open: boolean;
  openSeq: number;
  userId: string;
  platform: Platform;
  guildId: string | null;
  anchor: AnchorRect | null;
  fromDmHeader: boolean;
  seed: UserCardSeed | null;
  profile: UserProfileDto | null;
  loading: boolean;
  error: string | null;
};

const EMPTY_STATE: UserCardState = {
  open: false,
  openSeq: 0,
  userId: "",
  platform: "kook",
  guildId: null,
  anchor: null,
  fromDmHeader: false,
  seed: null,
  profile: null,
  loading: false,
  error: null,
};

const [userCard, setUserCard] = createStore<UserCardState>({ ...EMPTY_STATE });
export { userCard };

type CacheEntry = { data: UserProfileDto; at: number };
const cache = new Map<string, CacheEntry>();
const inflight = new Map<string, Promise<UserProfileDto>>();
const openListeners = new Set<() => void>();

let reqSeq = 0;
let openSeqCounter = 0;
let openedAt = 0;
let triggerEl: HTMLElement | null = null;
let nowFn: () => number = () => Date.now();

export function setUserCardClock(fn: () => number) {
  nowFn = fn;
}

export function onUserCardOpen(fn: () => void): () => void {
  openListeners.add(fn);
  return () => openListeners.delete(fn);
}

export function isUserCardTrigger(target: Node | null): boolean {
  return Boolean(triggerEl && target && (target === triggerEl || triggerEl.contains(target)));
}

export function currentUserCardAnchor(): AnchorRect | null {
  if (triggerEl?.isConnected) {
    const r = anchorOf(triggerEl);
    const vw = typeof window !== "undefined" ? window.innerWidth : 0;
    const vh = typeof window !== "undefined" ? window.innerHeight : 0;
    const outOfView =
      r.bottom <= 0 ||
      r.right <= 0 ||
      (vh > 0 && r.top >= vh) ||
      (vw > 0 && r.left >= vw);
    if (!outOfView) return r;
  }
  return userCard.anchor;
}

export function cacheKey(platform: Platform, userId: string, guildId?: string | null): string {
  return `${platform}:${guildId ?? ""}:${userId}`;
}

function buildLocalSeed(
  userId: string,
  platform: Platform,
  guildId: string | null,
  explicit?: Partial<UserCardSeed>,
): UserCardSeed {
  const member =
    guildId && session.members?.guildId === guildId
      ? session.members.items.find((m) => m.id === userId)
      : undefined;
  const cachedUser = session.users[userId];
  const dm = session.dms.find((c) => (c.platform ?? "kook") === platform && c.target.id === userId)?.target;
  const me = platformMeId(platform) === userId ? platformMeUser(platform) : undefined;

  const username =
    cleanUserText(explicit?.username) ||
    cleanUserText(member?.username) ||
    cleanUserText(dm?.username) ||
    cleanUserText(me?.name) ||
    "";
  const nickname =
    cleanUserText(explicit?.nickname) ||
    cleanUserText(member?.nickname) ||
    cleanUserText(dm?.nickname) ||
    "";
  const displayName =
    cleanUserText(explicit?.displayName) ||
    nickname ||
    username ||
    cleanUserText(cachedUser?.name) ||
    "";
  const identifyNum =
    explicit?.identifyNum ||
    member?.identifyNum ||
    dm?.identifyNum ||
    cachedUser?.tag ||
    me?.tag ||
    "";
  const rawPublic =
    explicit?.publicId ||
    (platform === "oopz"
      ? member?.pid || member?.commonId || cachedUser?.pid || cachedUser?.commonId || identifyNum
      : identifyNum
        ? `#${identifyNum}`
        : "");
  const avatar = explicit?.avatar || member?.avatar || dm?.avatar || cachedUser?.avatar || me?.avatar || "";
  const online =
    explicit?.online ?? member?.online ?? dm?.online ?? cachedUser?.online ?? (me ? true : undefined);
  const mobileOnline =
    explicit?.mobileOnline !== undefined
      ? explicit.mobileOnline
      : member
        ? member.online && Boolean(member.mobileOnline)
        : dm
          ? dm.online && Boolean(dm.mobileOnline)
          : cachedUser
            ? cachedUser.online && Boolean(cachedUser.mobileOnline)
            : undefined;
  const bot = explicit?.bot ?? member?.bot ?? dm?.bot;
  const system = explicit?.system ?? dm?.system;
  const color = explicit?.color || hexColor(member?.color) || cachedUser?.color;
  const roleIds = explicit?.roleIds ?? (member?.roles?.length ? [...member.roles] : undefined);
  const activity = explicit?.activity ?? (member?.online ? member.activity : undefined);

  return {
    id: userId,
    username,
    nickname,
    displayName,
    identifyNum,
    publicId: rawPublic,
    avatar,
    online,
    mobileOnline,
    bot,
    system,
    color,
    roleIds,
    activity,
  };
}

function fetchProfile(
  platform: Platform,
  userId: string,
  guildId: string | null,
  force = false,
): Promise<UserProfileDto> {
  const key = cacheKey(platform, userId, guildId);
  if (!force) {
    const hit = cache.get(key);
    if (hit && nowFn() - hit.at < USER_CARD_TTL_MS) return Promise.resolve(hit.data);
  }
  const existing = inflight.get(key);
  if (existing) return existing;

  const gen = platformGen(platform);
  const p = api
    .userProfile(userId, {
      guildId: guildId ?? undefined,
      platform: scopedPlatform(platform),
    })
    .then((data) => {
      if (gen === platformGen(platform)) cache.set(key, { data, at: nowFn() });
      return data;
    })
    .finally(() => {
      if (inflight.get(key) === p) inflight.delete(key);
    });

  inflight.set(key, p);
  return p;
}

export function openUserCard(input: OpenUserCardInput): Promise<void> {
  const userId = input.userId.trim();
  if (!userId) return Promise.resolve();
  const guildId = input.guildId?.trim() || null;

  if (
    userCard.open &&
    userCard.userId === userId &&
    userCard.platform === input.platform &&
    userCard.guildId === guildId &&
    input.trigger &&
    triggerEl === input.trigger
  ) {
    if (nowFn() - openedAt > 300) {
      closeUserCard(false);
    }
    return Promise.resolve();
  }

  for (const fn of openListeners) fn();

  const seq = ++reqSeq;
  const gen = platformGen(input.platform);
  openedAt = nowFn();
  triggerEl = input.trigger ?? null;

  const seed = buildLocalSeed(userId, input.platform, guildId, input.seed);
  const key = cacheKey(input.platform, userId, guildId);
  const hit = cache.get(key);
  const fresh = hit && nowFn() - hit.at < USER_CARD_TTL_MS ? hit.data : null;

  setUserCard({
    open: true,
    openSeq: ++openSeqCounter,
    userId,
    platform: input.platform,
    guildId,
    anchor: { ...input.anchor },
    fromDmHeader: Boolean(input.fromDmHeader),
    seed,
    profile: fresh,
    loading: !fresh,
    error: null,
  });

  if (fresh) return Promise.resolve();

  return fetchProfile(input.platform, userId, guildId).then(
    (data) => {
      if (seq !== reqSeq || gen !== platformGen(input.platform) || !userCard.open) return;
      setUserCard({ profile: data, loading: false, error: null });
    },
    (e) => {
      if (seq !== reqSeq || gen !== platformGen(input.platform) || !userCard.open) return;
      setUserCard({ loading: false, error: errorText(e) });
    },
  );
}

export function retryUserCard(): Promise<void> {
  if (!userCard.open || !userCard.userId) return Promise.resolve();
  const { userId, platform, guildId } = userCard;
  const seq = ++reqSeq;
  const gen = platformGen(platform);
  setUserCard({ loading: true, error: null });
  return fetchProfile(platform, userId, guildId, true).then(
    (data) => {
      if (seq !== reqSeq || gen !== platformGen(platform) || !userCard.open) return;
      setUserCard({ profile: data, loading: false, error: null });
    },
    (e) => {
      if (seq !== reqSeq || gen !== platformGen(platform) || !userCard.open) return;
      setUserCard({ loading: false, error: errorText(e) });
    },
  );
}

export function closeUserCard(refocus = false) {
  const el = triggerEl;
  reqSeq++;
  triggerEl = null;
  if (userCard.open) setUserCard({ ...EMPTY_STATE });
  if (refocus && el?.isConnected) el.focus();
}

export function resetUserCard(platform?: Platform) {
  if (!platform) {
    cache.clear();
    inflight.clear();
    closeUserCard(false);
    return;
  }
  const prefix = `${platform}:`;
  for (const k of [...cache.keys()]) if (k.startsWith(prefix)) cache.delete(k);
  for (const k of [...inflight.keys()]) if (k.startsWith(prefix)) inflight.delete(k);
  if (userCard.open && userCard.platform === platform) closeUserCard(false);
}

export function resolveUserCardRoles(
  profile: UserProfileDto | null,
  seed: UserCardSeed | null,
  guildId: string | null,
  platform: Platform,
): UserProfileRoleDto[] {
  if (!guildId) return [];
  if (profile?.guild?.inGuild === false) return [];
  if (profile?.guild?.roles?.length) return profile.guild.roles;
  const roleIds = profile?.guild ? (profile.guild.roleIds ?? []) : (seed?.roleIds ?? []);
  if (!roleIds.length) return [];
  const accessRoles = session.access[guildId]?.data?.roles;
  if (!accessRoles?.length) return [];
  const byId = new Map(
    accessRoles.filter((r) => r.id !== 0 && r.kind !== "everyone").map((r) => [r.id, r]),
  );
  const seen = new Set<number>();
  const resolved: Array<{ dto: UserProfileRoleDto; role: Role }> = [];
  for (const rid of roleIds) {
    if (rid === 0 || seen.has(rid)) continue;
    seen.add(rid);
    const hit = byId.get(rid);
    if (!hit) continue;
    resolved.push({
      dto: {
        id: hit.id,
        name: hit.name,
        color: hit.color,
        position: hit.position,
      },
      role: hit,
    });
  }
  resolved.sort((a, b) => {
    if (a.role.rank !== undefined && b.role.rank !== undefined) {
      return b.role.rank - a.role.rank || a.dto.id - b.dto.id;
    }
    return platform === "oopz"
      ? b.dto.position - a.dto.position || a.dto.id - b.dto.id
      : a.dto.position - b.dto.position || a.dto.id - b.dto.id;
  });
  return resolved.map((x) => x.dto);
}

export function resolveIsOwner(
  profile: UserProfileDto | null,
  guildId: string | null,
  userId: string,
): boolean {
  if (!guildId || !userId) return false;
  if (profile?.guild?.inGuild === false) return false;
  if (profile?.guild?.isOwner) return true;
  const ownerId = session.access[guildId]?.data?.ownerId;
  return Boolean(ownerId && ownerId === userId);
}

export function canMessageUser(): boolean {
  if (!userCard.open || !userCard.userId) return false;
  if (userCard.fromDmHeader) return false;
  if (platformMeId(userCard.platform) === userCard.userId) return false;
  const bot = userCard.profile?.bot ?? userCard.seed?.bot ?? false;
  const system = userCard.profile?.system ?? userCard.seed?.system ?? false;
  const deleted = userCard.profile?.deleted ?? false;
  if (bot || system || deleted) return false;
  if (ui.target.kind === "dm") {
    const curDm = session.dms.find((c) => c.code === (ui.target.kind === "dm" ? ui.target.chatId : ""));
    if (curDm && (curDm.platform ?? "kook") === userCard.platform && curDm.target.id === userCard.userId) {
      return false;
    }
  }
  return true;
}

export function anchorOf(el: Element): AnchorRect {
  const r = el.getBoundingClientRect();
  return { left: r.left, top: r.top, right: r.right, bottom: r.bottom, width: r.width, height: r.height };
}
