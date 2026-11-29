import { beforeAll, beforeEach, expect, test } from "bun:test";
import type { UserProfileDto } from "../../lib/api";
import {
  access,
  auto,
  calls,
  flush,
  hold,
  installSessionMocks,
  mem,
  mpage,
  reject,
  release,
  resetKookSession,
} from "./helpers/sessionFixture";

installSessionMocks();

const {
  setSession,
  selectGuild,
  selectChannel,
  logout,
  logoutOopz,
  setOopzSession,
  ensureMembers,
} = await import("../session");
const { setUi, DM_VIEW } = await import("../ui");
const {
  USER_CARD_TTL_MS,
  canMessageUser,
  closeUserCard,
  currentUserCardAnchor,
  isUserCardTrigger,
  onUserCardOpen,
  openUserCard,
  resetUserCard,
  resolveIsOwner,
  resolveUserCardRoles,
  retryUserCard,
  setUserCardClock,
  userCard,
} = await import("../userCard");

const ANCHOR = { left: 200, top: 120, right: 360, bottom: 156, width: 160, height: 36 };

let now = 10_000;

function sampleProfile(overrides: Partial<UserProfileDto> = {}): UserProfileDto {
  return {
    id: "u2",
    platform: "kook",
    username: "dm",
    nickname: "小测",
    identifyNum: "3411",
    publicId: "#3411",
    avatar: "https://img.kookapp.cn/a.png",
    online: true,
    bio: "测试简介",
    joinedPlatformText: "已加入KOOK 2年",
    guild: {
      guildId: "A",
      inGuild: true,
      isOwner: false,
      roles: [{ id: 10, name: "管理员", color: 0xff0000, position: 1 }],
      roleIds: [10],
      joinedAt: 1_731_665_526_000,
    },
    ...overrides,
  };
}

beforeAll(() => installSessionMocks());

beforeEach(async () => {
  now = 10_000;
  setUserCardClock(() => now);
  resetUserCard();
  await resetKookSession(logout, setSession);
});

test("0ms 用本地 seed 秒开并异步补全远端资料，命中 30s TTL 缓存不重复请求", async () => {
  auto.members = () => mpage([{ ...mem("u2", true, "小测"), identifyNum: "3411", roles: [10] }]);
  auto.user_profile = () => sampleProfile();
  await selectGuild("A");
  await ensureMembers();

  hold.add("user_profile");
  const p = openUserCard({ userId: "u2", platform: "kook", guildId: "A", anchor: ANCHOR });
  expect(userCard.open).toBe(true);
  expect(userCard.loading).toBe(true);
  expect(userCard.seed?.nickname).toBe("小测");
  expect(userCard.seed?.publicId).toBe("#3411");
  expect(userCard.profile).toBeNull();

  release("user_profile", sampleProfile());
  await p;
  expect(userCard.loading).toBe(false);
  expect(userCard.profile?.bio).toBe("测试简介");
  expect(calls.filter((c) => c.cmd === "user_profile").length).toBe(1);

  hold.delete("user_profile");
  closeUserCard(false);
  now += USER_CARD_TTL_MS - 1_000;
  await openUserCard({ userId: "u2", platform: "kook", guildId: "A", anchor: ANCHOR });
  expect(userCard.loading).toBe(false);
  expect(userCard.profile?.bio).toBe("测试简介");
  expect(calls.filter((c) => c.cmd === "user_profile").length).toBe(1);

  closeUserCard(false);
  now += 2_000;
  await openUserCard({ userId: "u2", platform: "kook", guildId: "A", anchor: ANCHOR });
  expect(calls.filter((c) => c.cmd === "user_profile").length).toBe(2);
});

test("并发打开同一用户去重请求，切换目标时丢弃迟到响应", async () => {
  hold.add("user_profile");
  const p1 = openUserCard({ userId: "u2", platform: "kook", guildId: "A", anchor: ANCHOR });
  const p2 = openUserCard({ userId: "u2", platform: "kook", guildId: "A", anchor: ANCHOR });
  expect(calls.filter((c) => c.cmd === "user_profile").length).toBe(1);

  const p3 = openUserCard({ userId: "u3", platform: "kook", guildId: "A", anchor: ANCHOR });
  expect(calls.filter((c) => c.cmd === "user_profile").length).toBe(2);

  release("user_profile", sampleProfile({ id: "u2", username: "旧目标" }), (a) => a.userId === "u2");
  await Promise.all([p1, p2]);
  expect(userCard.userId).toBe("u3");
  expect(userCard.profile).toBeNull();

  release("user_profile", sampleProfile({ id: "u3", username: "新目标" }), (a) => a.userId === "u3");
  await p3;
  expect(userCard.profile?.username).toBe("新目标");
});

test("请求失败展示错误并保留本地 seed，重试成功后恢复", async () => {
  auto.user_profile = () => reject("local", "未找到该用户");
  await openUserCard({
    userId: "u9",
    platform: "kook",
    anchor: ANCHOR,
    seed: { id: "u9", username: "本地名" },
  });
  expect(userCard.open).toBe(true);
  expect(userCard.error).toBe("未找到该用户");
  expect(userCard.seed?.username).toBe("本地名");

  auto.user_profile = () => sampleProfile({ id: "u9", username: "远端名" });
  await retryUserCard();
  expect(userCard.error).toBeNull();
  expect(userCard.profile?.username).toBe("远端名");
});

test("切换频道、切服务器、单平台退出与登出时关闭浮层并清理缓存", async () => {
  auto.user_profile = ({ userId, platform }) =>
    sampleProfile({ id: userId, platform: platform ?? "kook" });
  await selectGuild("A");

  let menuCloses = 0;
  const off = onUserCardOpen(() => menuCloses++);
  await openUserCard({ userId: "u2", platform: "kook", guildId: "A", anchor: ANCHOR });
  expect(menuCloses).toBe(1);
  expect(userCard.open).toBe(true);

  await selectChannel("A-t2");
  expect(userCard.open).toBe(false);

  setOopzSession({ uid: "o-me", pid: "100", name: "我", avatar: "" });
  await openUserCard({ userId: "o-u2", platform: "oopz", anchor: ANCHOR });
  expect(userCard.open).toBe(true);
  await logoutOopz();
  expect(userCard.open).toBe(false);

  const before = calls.filter((c) => c.cmd === "user_profile").length;
  setOopzSession({ uid: "o-me2", pid: "101", name: "我2", avatar: "" });
  await openUserCard({ userId: "o-u2", platform: "oopz", anchor: ANCHOR });
  expect(calls.filter((c) => c.cmd === "user_profile").length).toBe(before + 1);

  await logout();
  expect(userCard.open).toBe(false);
  off();
});

test("角色与服主支持前端 session.access 兜底解析，按平台规则排序", async () => {
  setSession("access", "A", {
    status: "ready",
    data: {
      ...access("A", {
        roles: [
          { id: 30, name: "成员", color: 0x112233, position: 3, hoist: false, permissions: 0 },
          { id: 10, name: "管理员", color: 0xff0000, position: 1, hoist: false, permissions: 0 },
        ],
      }),
      ownerId: "u-owner",
    },
  });

  const kookRoles = resolveUserCardRoles(
    sampleProfile({ guild: { guildId: "A", inGuild: true, roles: [], roleIds: [0, 30, 10] } }),
    null,
    "A",
    "kook",
  );
  expect(kookRoles.map((r) => r.id)).toEqual([10, 30]);
  expect(resolveIsOwner(sampleProfile({ id: "u-owner", guild: { guildId: "A" } }), "A", "u-owner")).toBe(true);
  expect(
    resolveUserCardRoles(
      sampleProfile({ guild: { guildId: "A", inGuild: false, roleIds: [10] } }),
      null,
      "A",
      "kook",
    ),
  ).toEqual([]);

  const oopzRoles = resolveUserCardRoles(
    sampleProfile({ platform: "oopz", guild: { guildId: "A", roles: [], roleIds: [10, 30] } }),
    null,
    "A",
    "oopz",
  );
  expect(oopzRoles.map((r) => r.id)).toEqual([30, 10]);

  setSession("access", "B", {
    status: "ready",
    data: {
      guildId: "B",
      ownerId: "",
      master: false,
      myRoles: [],
      everyoneRoleId: 500,
      roles: [
        { id: 500, name: "全体成员", color: 0, position: 1, hoist: false, permissions: 0, kind: "everyone", rank: 1 },
        { id: 501, name: "高级管理员", color: 0x00ff00, position: 99, hoist: true, permissions: 0, kind: "custom", rank: 99 },
        { id: 502, name: "域主", color: 0xff0000, position: 99999, hoist: true, permissions: 0, kind: "owner", rank: 99999 },
      ],
    },
  });
  const rankedOopz = resolveUserCardRoles(
    sampleProfile({ platform: "oopz", guild: { guildId: "B", roles: [], roleIds: [500, 501, 502] } }),
    null,
    "B",
    "oopz",
  );
  expect(rankedOopz.map((r) => r.id)).toEqual([502, 501]);
});

test("私信按钮严格过滤本人、机器人、系统、已注销与当前私信对象", async () => {
  auto.user_profile = ({ userId }) => sampleProfile({ id: userId });

  await openUserCard({ userId: "me", platform: "kook", anchor: ANCHOR });
  expect(canMessageUser()).toBe(false);

  auto.user_profile = () => sampleProfile({ id: "u-bot", bot: true });
  await openUserCard({ userId: "u-bot", platform: "kook", anchor: ANCHOR });
  expect(canMessageUser()).toBe(false);

  auto.user_profile = () => sampleProfile({ id: "u-sys", system: true });
  await openUserCard({ userId: "u-sys", platform: "kook", anchor: ANCHOR });
  expect(canMessageUser()).toBe(false);

  auto.user_profile = () => sampleProfile({ id: "u-del", deleted: true });
  await openUserCard({ userId: "u-del", platform: "kook", anchor: ANCHOR });
  expect(canMessageUser()).toBe(false);

  auto.user_profile = () => sampleProfile({ id: "u-ok" });
  await openUserCard({ userId: "u-ok", platform: "kook", anchor: ANCHOR });
  expect(canMessageUser()).toBe(true);

  await openUserCard({ userId: "u-ok", platform: "kook", anchor: ANCHOR, fromDmHeader: true });
  expect(canMessageUser()).toBe(false);

  setSession("dms", [
    {
      code: "c1",
      platform: "kook",
      target: { id: "u-ok", username: "u-ok", nickname: "", identifyNum: "1", avatar: "", online: true, bot: false, system: false },
      preview: "",
      latestAt: 1,
      readAt: 0,
      unread: 0,
    },
  ]);
  setUi({ view: DM_VIEW, target: { kind: "dm", chatId: "c1" } });
  await openUserCard({ userId: "u-ok", platform: "kook", anchor: ANCHOR });
  await flush();
  expect(canMessageUser()).toBe(false);
});

test("同触发器 300ms 内维持打开不闪烁，超过 300ms 再点关闭，换触发器重定位", async () => {
  auto.user_profile = () => sampleProfile();
  let rectA = { left: 100, top: 100, right: 200, bottom: 130, width: 100, height: 30 };
  const childNode = {} as Node;
  const triggerA = {
    isConnected: true,
    contains: (n: Node | null) => n === childNode,
    getBoundingClientRect: () => rectA,
  } as unknown as HTMLElement;
  const triggerB = {
    isConnected: true,
    contains: () => false,
    getBoundingClientRect: () => ({ left: 420, top: 260, right: 520, bottom: 290, width: 100, height: 30 }),
  } as unknown as HTMLElement;

  let opens = 0;
  const off = onUserCardOpen(() => opens++);

  await openUserCard({ userId: "u2", platform: "kook", guildId: "A", anchor: rectA, trigger: triggerA });
  const seq1 = userCard.openSeq;
  expect(userCard.open).toBe(true);
  expect(opens).toBe(1);
  expect(isUserCardTrigger(triggerA)).toBe(true);
  expect(isUserCardTrigger(childNode)).toBe(true);
  expect(isUserCardTrigger(triggerB)).toBe(false);

  rectA = { left: 140, top: 180, right: 240, bottom: 210, width: 100, height: 30 };
  expect(currentUserCardAnchor()).toEqual(rectA);

  rectA = { left: 140, top: -40, right: 240, bottom: 0, width: 100, height: 40 };
  expect(currentUserCardAnchor()).toEqual({ left: 100, top: 100, right: 200, bottom: 130, width: 100, height: 30 });
  rectA = { left: 140, top: 180, right: 240, bottom: 210, width: 100, height: 30 };

  now += 150;
  await openUserCard({ userId: "u2", platform: "kook", guildId: "A", anchor: rectA, trigger: triggerA });
  expect(userCard.open).toBe(true);
  expect(userCard.openSeq).toBe(seq1);
  expect(opens).toBe(1);

  await openUserCard({
    userId: "u2",
    platform: "kook",
    guildId: "A",
    anchor: { left: 420, top: 260, right: 520, bottom: 290, width: 100, height: 30 },
    trigger: triggerB,
  });
  expect(userCard.open).toBe(true);
  expect(userCard.openSeq).toBeGreaterThan(seq1);
  expect(isUserCardTrigger(triggerB)).toBe(true);

  now += 350;
  await openUserCard({
    userId: "u2",
    platform: "kook",
    guildId: "A",
    anchor: { left: 420, top: 260, right: 520, bottom: 290, width: 100, height: 30 },
    trigger: triggerB,
  });
  expect(userCard.open).toBe(false);
  expect(isUserCardTrigger(triggerB)).toBe(false);
  off();
});

test("远端空 guild 不回退 seed 角色，guild 缺失时允许回退，displayName 不污染 username 且不短路在线态", async () => {
  setSession("access", "A", {
    status: "ready",
    data: access("A", {
      roles: [{ id: 10, name: "管理员", color: 0xff0000, position: 1, hoist: false, permissions: 0 }],
    }),
  });
  expect(
    resolveUserCardRoles(
      sampleProfile({ guild: { guildId: "A", inGuild: true, roles: [], roleIds: [] } }),
      { id: "u2", roleIds: [10] },
      "A",
      "kook",
    ),
  ).toEqual([]);
  expect(
    resolveUserCardRoles(
      sampleProfile({ guild: undefined }),
      { id: "u2", roleIds: [10] },
      "A",
      "kook",
    ).map((r) => r.id),
  ).toEqual([10]);

  auto.members = () => mpage([{ ...mem("u5", true, "群昵称"), username: "真用户名", identifyNum: "8888" }]);
  await selectGuild("A");
  await ensureMembers();
  setSession("users", "u6", { id: "u6", name: "缓存显示名", online: true });

  hold.add("user_profile");
  const p5 = openUserCard({
    userId: "u5",
    platform: "kook",
    guildId: "A",
    anchor: ANCHOR,
    seed: { id: "u5", displayName: "未知用户", online: undefined },
  });
  expect(userCard.seed?.username).toBe("真用户名");
  expect(userCard.seed?.displayName).toBe("群昵称");
  expect(userCard.seed?.online).toBe(true);

  const p6 = openUserCard({
    userId: "u6",
    platform: "kook",
    guildId: "A",
    anchor: ANCHOR,
    seed: { id: "u6", displayName: "仅显示名" },
  });
  expect(userCard.seed?.username).toBe("");
  expect(userCard.seed?.displayName).toBe("仅显示名");
  expect(userCard.seed?.online).toBe(true);

  release("user_profile", sampleProfile({ id: "u5" }), (a) => a.userId === "u5");
  release("user_profile", sampleProfile({ id: "u6" }), (a) => a.userId === "u6");
  await Promise.all([p5, p6]);
  hold.delete("user_profile");
});

test("buildLocalSeed 按来源截断 mobileOnline，不被陈旧 dm 或 cachedUser 穿透污染", async () => {
  auto.members = () =>
    mpage([{ ...mem("u7", true, "桌面成员"), online: true, mobileOnline: undefined }]);
  await selectGuild("A");
  await ensureMembers();

  const dmTarget = (id: string, mobileOnline?: boolean) => ({
    id, username: id, nickname: "", identifyNum: "0001", avatar: "", online: true, mobileOnline, bot: false, system: false,
  });
  setSession("users", "u7", { id: "u7", name: "桌面成员", online: true, mobileOnline: true });
  setSession("users", "u8", { id: "u8", name: "私信对象", online: true, mobileOnline: true });
  setSession("users", "u9", { id: "u9", name: "仅缓存", online: true, mobileOnline: true });
  setSession("dms", [
    { code: "c7", platform: "kook", target: dmTarget("u7", true), preview: "", latestAt: 1, readAt: 0, unread: 0 },
    { code: "c8", platform: "kook", target: dmTarget("u8", undefined), preview: "", latestAt: 1, readAt: 0, unread: 0 },
  ]);

  hold.add("user_profile");
  const p7 = openUserCard({ userId: "u7", platform: "kook", guildId: "A", anchor: ANCHOR });
  expect(userCard.seed?.mobileOnline).toBe(false);

  const p7Explicit = openUserCard({ userId: "u7", platform: "kook", guildId: "A", anchor: ANCHOR, seed: { id: "u7", mobileOnline: true } });
  expect(userCard.seed?.mobileOnline).toBe(true);

  const p8 = openUserCard({ userId: "u8", platform: "kook", guildId: "A", anchor: ANCHOR });
  expect(userCard.seed?.mobileOnline).toBe(false);

  const p9 = openUserCard({ userId: "u9", platform: "kook", guildId: "A", anchor: ANCHOR });
  expect(userCard.seed?.mobileOnline).toBe(true);

  release("user_profile", sampleProfile({ id: "u7" }), (a) => a.userId === "u7");
  release("user_profile", sampleProfile({ id: "u8" }), (a) => a.userId === "u8");
  release("user_profile", sampleProfile({ id: "u9" }), (a) => a.userId === "u9");
  await Promise.all([p7, p7Explicit, p8, p9]);
  hold.delete("user_profile");
});
