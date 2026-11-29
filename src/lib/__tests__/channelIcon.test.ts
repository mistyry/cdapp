import { expect, test } from "bun:test";
import { channelIcon } from "../channelIcon";
import { Perm, channelCaps, type GuildAccess, type OopzChannelAccess } from "../perms";
import type { Channel } from "../../stores/types";

const ch = (type: Channel["type"], extra: Partial<Channel> = {}): Channel => ({
  id: "c",
  name: "c",
  type,
  overwrites: [],
  userOverwrites: [],
  ...extra,
});
const deny = (bits: number, roleId = 0) => [{ roleId, allow: 0, deny: bits }];
const full = Perm.VIEW | Perm.SEND | Perm.VOICE_CONNECT;

const kookAccess = (everyone = full, master = false): GuildAccess => ({
  guildId: "g",
  ownerId: "o",
  master,
  myRoles: [],
  roles: [{ id: 0, name: "@全体成员", color: 0, position: 999, hoist: false, permissions: everyone }],
});

const oopzAccessOf = (p: Partial<GuildAccess> = {}): GuildAccess => ({
  guildId: "a",
  ownerId: "",
  master: false,
  myRoles: [2],
  roles: [{ id: 2, name: "全体成员", color: 0, position: 1, hoist: false, permissions: 0, kind: "everyone", rank: 1 }],
  everyoneRoleId: 2,
  privateChannels: [],
  privilegeKeys: [],
  ...p,
});

const oa = (p: Partial<OopzChannelAccess> = {}): OopzChannelAccess => ({
  accessEnabled: false,
  textControlEnabled: false,
  textRoles: [],
  voiceControlEnabled: false,
  voiceRoles: [],
  articleControlEnabled: false,
  articleRoles: [],
  textGapSecond: 0,
  articleGapSecond: 0,
  commentGapSecond: 0,
  ...p,
});

const kookCaps = (c: Channel, perms = full, master = false) =>
  channelCaps("kook", kookAccess(perms, master), "me", c);

test("普通文字与语音", () => {
  const t = ch("text");
  const v = ch("voice");
  expect(channelIcon(t, kookCaps(t))).toMatchObject({ base: "text", lock: false, restricted: false, label: "文字频道" });
  expect(channelIcon(v, kookCaps(v))).toMatchObject({ base: "voice", lock: false, restricted: false, label: "语音频道" });
});

test("密码语音显示锁，已有连接权限时仍保留", () => {
  const v = ch("voice", { password: true });
  const t = ch("text", { password: true });
  expect(channelIcon(v, kookCaps(v, full, true))).toMatchObject({
    lock: true,
    restricted: false,
    badge: "password",
    label: "需要密码",
    parts: ["需要密码", "语音频道"],
  });
  expect(channelIcon(t, kookCaps(t)).lock).toBe(false);
});

test("KOOK 受限标识看私密标记与 @全体成员 限制，不看覆盖数组是否为空", () => {
  const tView = ch("text", { overwrites: deny(Perm.VIEW) });
  const vConn = ch("voice", { overwrites: deny(Perm.VOICE_CONNECT) });
  const tSend = ch("text", { overwrites: deny(Perm.SEND) });
  const tRole = ch("text", { overwrites: deny(Perm.VIEW, 5) });
  const vBoth = ch("voice", { password: true, overwrites: deny(Perm.VIEW) });
  expect(channelIcon(tView, kookCaps(tView, full, true)).restricted).toBe(true);
  expect(channelIcon(vConn, kookCaps(vConn, full, true)).restricted).toBe(true);
  expect(channelIcon(tSend, kookCaps(tSend)).restricted).toBe(false);
  expect(channelIcon(tRole, kookCaps(tRole)).restricted).toBe(false);
  expect(channelIcon(vBoth, kookCaps(vBoth, full, true))).toMatchObject({ lock: true, restricted: true, badge: "password" });
});

test("当前账号的限制写入提示，依据未知时不推断", () => {
  const t = ch("text");
  const vBoth = ch("voice", { password: true, overwrites: deny(Perm.VIEW) });
  expect(channelIcon(t, kookCaps(t, Perm.VIEW)).label).toBe("只读");
  expect(channelIcon(vBoth, kookCaps(vBoth, Perm.VIEW)).parts).toEqual(["没有连接权限", "需要密码", "受限频道", "语音频道"]);
  expect(channelIcon(ch("voice"), null).label).toBe("语音频道");
  expect(channelIcon(ch("unknown"), null).base).toBe("unknown");
});

test("双平台帖子频道与 OOPZ 密码/私密/只读图标语义统一", () => {
  const kookPrivArt = ch("unknown", { article: true, isPrivate: true });
  expect(channelIcon(kookPrivArt, kookCaps(kookPrivArt, full, true))).toMatchObject({
    base: "article",
    lock: false,
    restricted: true,
    badge: "private",
    parts: ["受限频道", "帖子频道"],
  });

  const oopzPwOnly = ch("voice", { password: true, secret: true, oopzAccess: oa({ accessEnabled: false }) });
  expect(channelIcon(oopzPwOnly, channelCaps("oopz", oopzAccessOf(), "o1", oopzPwOnly))).toMatchObject({
    base: "voice",
    lock: true,
    restricted: false,
    badge: "password",
    parts: ["需要密码", "语音频道"],
  });

  const oopzPwAndPriv = ch("voice", { password: true, secret: true, oopzAccess: oa({ accessEnabled: true }) });
  expect(channelIcon(oopzPwAndPriv, channelCaps("oopz", oopzAccessOf(), "o1", oopzPwAndPriv))).toMatchObject({
    base: "voice",
    lock: true,
    restricted: true,
    badge: "password",
    parts: ["需要密码", "受限频道", "语音频道"],
  });

  const oopzPrivArt = ch("unknown", { article: true, secret: true, oopzAccess: oa({ accessEnabled: true }) });
  expect(channelIcon(oopzPrivArt, channelCaps("oopz", oopzAccessOf(), "o1", oopzPrivArt))).toMatchObject({
    base: "article",
    restricted: true,
    badge: "private",
    label: "无权访问",
    parts: ["无权访问", "受限频道", "帖子频道"],
  });

  const oopzRoArt = ch("unknown", {
    article: true,
    oopzAccess: oa({ articleControlEnabled: true, articleRoles: [100] }),
  });
  expect(channelIcon(oopzRoArt, channelCaps("oopz", oopzAccessOf(), "o1", oopzRoArt))).toMatchObject({
    base: "article",
    restricted: false,
    badge: "readonly",
    label: "只读",
    parts: ["只读", "帖子频道"],
  });

  const oopzRoText = ch("text", {
    oopzAccess: oa({ textControlEnabled: true, textRoles: [100] }),
  });
  expect(channelIcon(oopzRoText, channelCaps("oopz", oopzAccessOf(), "o1", oopzRoText))).toMatchObject({
    base: "text",
    restricted: false,
    badge: "readonly",
    label: "只读",
    parts: ["只读", "文字频道"],
  });
});
