import { expect, test } from "bun:test";
import type { UserProfileDto } from "../../lib/api";
import {
  cleanUserText,
  computeUserCardPosition,
  filterDisplayRoles,
  formatStartedElapsed,
  resolveUserCardView,
} from "../userCardView";

function sampleProfile(overrides: Partial<UserProfileDto> = {}): UserProfileDto {
  return {
    id: "u2",
    platform: "kook",
    username: "真实名",
    nickname: "",
    identifyNum: "3411",
    publicId: "#3411",
    avatar: "https://img.kookapp.cn/a.png",
    online: true,
    ...overrides,
  };
}

test("远端 profile 到达后不再回退过期 seed 昵称与名称颜色", () => {
  const loadedNoNick = resolveUserCardView({
    platform: "kook",
    guildId: "A",
    profile: sampleProfile({
      username: "原名",
      nickname: "",
      guild: { guildId: "A", inGuild: true, roles: [], roleIds: [] },
    }),
    seed: { id: "u2", username: "原名", nickname: "旧群昵称", color: "#ff0000" },
    roles: [],
    isOwner: false,
    bannerBroken: false,
  });
  expect(loadedNoNick.nickname).toBe("");
  expect(loadedNoNick.displayName).toBe("原名");
  expect(loadedNoNick.nameColor).toBeUndefined();

  const loading = resolveUserCardView({
    platform: "kook",
    guildId: "A",
    profile: null,
    seed: { id: "u2", username: "原名", nickname: "本地群昵称", color: "#ff0000", online: true, mobileOnline: true },
    roles: [],
    isOwner: false,
    bannerBroken: false,
  });
  expect(loading.nickname).toBe("本地群昵称");
  expect(loading.displayName).toBe("本地群昵称");
  expect(loading.nameColor).toBe("#ff0000");
  expect(loading.mobileOnline).toBe(true);
  expect(loading.presenceText).toBe("手机在线");

  const loadedDesktop = resolveUserCardView({
    platform: "kook",
    guildId: "A",
    profile: sampleProfile({ online: true, mobileOnline: false }),
    seed: { id: "u2", online: true, mobileOnline: true },
    roles: [],
    isOwner: false,
    bannerBroken: false,
  });
  expect(loadedDesktop.mobileOnline).toBe(false);
  expect(loadedDesktop.presenceText).toBe("在线");

  const leftGuild = resolveUserCardView({
    platform: "kook",
    guildId: "A",
    profile: sampleProfile({ guild: { guildId: "A", inGuild: false } }),
    seed: { id: "u2", color: "#00ff00" },
    roles: [],
    isOwner: false,
    bannerBroken: false,
  });
  expect(leftGuild.notInGuild).toBe(true);
  expect(leftGuild.notInGuildText).toBe("不在当前服务器");
  expect(leftGuild.nameColor).toBeUndefined();

  const leftOopz = resolveUserCardView({
    platform: "oopz",
    guildId: "area1",
    profile: sampleProfile({ platform: "oopz", guild: { guildId: "area1", inGuild: false } }),
    seed: null,
    roles: [],
    isOwner: false,
    bannerBroken: false,
  });
  expect(leftOopz.notInGuildText).toBe("不在当前域");
});

test("展示名与公开标识不被占位文本污染", () => {
  expect(cleanUserText("未知用户")).toBe("");
  expect(cleanUserText("  ")).toBe("");
  expect(cleanUserText(" 小明 ")).toBe("小明");

  const seedOnlyDisplay = resolveUserCardView({
    platform: "kook",
    guildId: "A",
    profile: null,
    seed: { id: "u2", displayName: "群昵称", identifyNum: "3411", publicId: "#3411" },
    roles: [],
    isOwner: false,
    bannerBroken: false,
  });
  expect(seedOnlyDisplay.displayName).toBe("群昵称");
  expect(seedOnlyDisplay.username).toBe("");
  expect(seedOnlyDisplay.publicId).toBe("#3411");

  const placeholderSeed = resolveUserCardView({
    platform: "kook",
    guildId: "A",
    profile: null,
    seed: { id: "u2", username: "未知用户", displayName: "未知用户", identifyNum: "3411", publicId: "#3411" },
    roles: [],
    isOwner: false,
    bannerBroken: false,
  });
  expect(placeholderSeed.displayName).toBe("未知用户");
  expect(placeholderSeed.publicId).toBe("#3411");
});

test("OOPZ 域主同名身份组去重，保留改名后的域主身份组", () => {
  const roles = [
    { id: 1, name: "域主", color: 0, position: 99_999 },
    { id: 2, name: "管理员", color: 0, position: 98 },
  ];
  expect(filterDisplayRoles(roles, "oopz", true).map((r) => r.id)).toEqual([2]);
  expect(filterDisplayRoles(roles, "kook", true).map((r) => r.id)).toEqual([1, 2]);

  const renamed = [
    { id: 1, name: "老大", color: 0, position: 99_999 },
    { id: 2, name: "管理员", color: 0, position: 98 },
  ];
  expect(filterDisplayRoles(renamed, "oopz", true).map((r) => r.id)).toEqual([1, 2]);
});

test("活动时长不足 1 分钟与边界定位计算一致", () => {
  const now = 1_700_000_000_000;
  expect(formatStartedElapsed(now - 15_000, now)).toBe("不足 1 分钟");
  expect(formatStartedElapsed(now - 131_000, now)).toBe("已持续 2 分钟");
  expect(formatStartedElapsed(now - 3_600_000, now)).toBe("已持续 1 小时");
  expect(formatStartedElapsed(now - 5_400_000, now)).toBe("已持续 1 小时 30 分钟");
  expect(formatStartedElapsed(now + 10_000, now)).toBe("");

  const rightPos = computeUserCardPosition(
    { left: 100, top: 100, right: 200, bottom: 136, width: 100, height: 36 },
    304,
    240,
    36,
    1200,
    800,
  );
  expect(rightPos).toEqual({ left: 210, top: 100 });

  const leftPos = computeUserCardPosition(
    { left: 950, top: 10, right: 1180, bottom: 46, width: 230, height: 36 },
    320,
    240,
    36,
    1200,
    800,
  );
  expect(leftPos).toEqual({ left: 620, top: 44 });
});

test("简介保留前导空格与空行，纯空白简介归空", () => {
  const formatted = resolveUserCardView({
    platform: "kook",
    guildId: "A",
    profile: sampleProfile({ bio: "\n  第一行\n  第二行  " }),
    seed: null,
    roles: [],
    isOwner: false,
    bannerBroken: false,
  });
  expect(formatted.bio).toBe("\n  第一行\n  第二行  ");

  const blank = resolveUserCardView({
    platform: "kook",
    guildId: "A",
    profile: sampleProfile({ bio: "  \n\t  " }),
    seed: null,
    roles: [],
    isOwner: false,
    bannerBroken: false,
  });
  expect(blank.bio).toBe("");
});
