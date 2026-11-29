import { beforeAll, beforeEach, expect, mock, test } from "bun:test";

type Call = { cmd: string; args: unknown; options?: { headers?: Record<string, string> } };
const calls: Call[] = [];
let nextError: unknown = null;

class MockChannel {}

function installApiMocks() {
  mock.module("@tauri-apps/api/core", () => ({
    invoke: (cmd: string, args: unknown, options?: { headers?: Record<string, string> }) => {
      calls.push({ cmd, args, options });
      if (nextError !== null) {
        const e = nextError;
        nextError = null;
        return Promise.reject(e);
      }
      return Promise.resolve({ url: "https://cdn/img.png", id: "m1", code: "c1", createAt: 1 });
    },
    Channel: MockChannel,
  }));
}

installApiMocks();

const { api, setOopzUnauthorizedHandler, setUnauthorizedHandler } = await import("../api");

beforeAll(() => installApiMocks());

beforeEach(() => {
  calls.length = 0;
  nextError = null;
});

test("setActivePlatform 与 shareTelemetry 按约定命名透传命令", async () => {
  await api.setActivePlatform("oopz");
  await api.shareTelemetry();
  expect(calls.map((c) => [c.cmd, c.args])).toEqual([
    ["set_active_platform", { platform: "oopz" }],
    ["share_telemetry", undefined],
  ]);
});

test("频道、私信、表情回应与管理命令透传多平台上下文且保留默认 KOOK 入参", async () => {
  await api.messages("c1", "b1");
  await api.messages("c1", "b1", { guildId: "g1", platform: "oopz" });
  await api.updateMessage("m1", "hi", { guildId: "g1", channelId: "c1", rawTimestamp: "10001", platform: "oopz" });
  await api.deleteMessage("m1", { guildId: "g1", channelId: "c1", rawTimestamp: "10001", platform: "oopz" });
  await api.reaction("m1", "👍", true, { guildId: "g1", channelId: "c1", anchorId: "u1", platform: "oopz" });
  await api.updateDmMessage("dm1", "edited", { channelId: "chat1", targetId: "u2", rawTimestamp: "20002", platform: "oopz" });
  await api.deleteDmMessage("dm1", { channelId: "chat1", targetId: "u2", rawTimestamp: "20002", platform: "oopz" });
  await api.dmReaction("dm1", "🎉", false, { channelId: "chat1", targetId: "u2", anchorId: "u2", platform: "oopz" });
  await api.voiceJoin("vc1", 9, false, false, null, "pw", { platform: "oopz", guildId: "g1" });
  await api.voiceMove("vc2", "u2", { fromChannelId: "vc1", guildId: "g1", platform: "oopz" });
  await api.shareSdkSync("oopz");

  expect(calls[0]).toEqual({ cmd: "messages", args: { channelId: "c1", before: "b1" }, options: undefined });
  expect(calls[1]?.args).toEqual({ channelId: "c1", before: "b1", guildId: "g1", platform: "oopz" });
  expect(calls[2]?.args).toEqual({ msgId: "m1", content: "hi", guildId: "g1", channelId: "c1", rawTimestamp: "10001", platform: "oopz" });
  expect(calls[3]?.args).toEqual({ msgId: "m1", guildId: "g1", channelId: "c1", rawTimestamp: "10001", platform: "oopz" });
  expect(calls[4]?.args).toEqual({ msgId: "m1", emoji: "👍", add: true, guildId: "g1", channelId: "c1", anchorId: "u1", platform: "oopz" });
  expect(calls[5]?.args).toEqual({ msgId: "dm1", content: "edited", channelId: "chat1", targetId: "u2", rawTimestamp: "20002", platform: "oopz" });
  expect(calls[6]?.args).toEqual({ msgId: "dm1", channelId: "chat1", targetId: "u2", rawTimestamp: "20002", platform: "oopz" });
  expect(calls[7]?.args).toEqual({ msgId: "dm1", emoji: "🎉", add: false, channelId: "chat1", targetId: "u2", anchorId: "u2", platform: "oopz" });
  expect(calls[8]?.args).toEqual({ channelId: "vc1", request: 9, audio: { muted: false, deafened: false, micBeforeDeaf: null }, password: "pw", guildId: "g1", platform: "oopz" });
  expect(calls[9]?.args).toEqual({ channelId: "vc2", userId: "u2", fromChannelId: "vc1", guildId: "g1", platform: "oopz" });
  expect(calls[10]?.args).toEqual({ platform: "oopz" });
});

test("upload 保留原始字节体并用 x-platform 区分未认证回调", async () => {
  const bytes = new Uint8Array([1, 2, 3, 4]);
  const kookHits: string[] = [];
  const oopzHits: string[] = [];
  setUnauthorizedHandler((m) => kookHits.push(m), () => 1);
  setOopzUnauthorizedHandler((m) => oopzHits.push(m), () => 2);

  await api.upload("up1", "图.png", bytes, "oopz");
  expect(calls[0]?.args instanceof Uint8Array).toBe(true);
  expect(calls[0]?.options?.headers).toEqual({
    "x-upload-id": "up1",
    "x-file-name": encodeURIComponent("图.png"),
    "x-platform": "oopz",
  });

  nextError = JSON.stringify({ kind: "unauthorized", message: "OOPZ 凭据失效" });
  await expect(api.upload("up2", "b.png", bytes, "oopz")).rejects.toBeDefined();
  expect(oopzHits).toEqual(["OOPZ 凭据失效"]);
  expect(kookHits).toEqual([]);
});

test("shareStart、watchStart 与 voiceLeave 按 platform 路由未认证回调且保持默认兼容入参", async () => {
  const kookHits: string[] = [];
  const oopzHits: string[] = [];
  setUnauthorizedHandler((m) => kookHits.push(m), () => 1);
  setOopzUnauthorizedHandler((m) => oopzHits.push(m), () => 2);

  const frames = new MockChannel() as unknown as Parameters<typeof api.watchStart>[3];
  const shareParams = {
    channelId: "ov1",
    sourceKind: "screen" as const,
    sourceId: "1",
    sourcePid: 0,
    resolution: 720,
    frameRate: 30,
    audio: false,
  };

  await api.shareStart(shareParams);
  await api.shareStart(shareParams, "oopz");
  await api.watchStart("ov1", "ou2", 80, frames);
  await api.watchStart("ov1", "ou2", 80, frames, "oopz");
  await api.voiceLeave();
  await api.voiceLeave(42);
  await api.voiceLeave("kook");
  await api.voiceLeave("oopz");

  expect(calls.map((c) => [c.cmd, c.args])).toEqual([
    ["share_start", { params: shareParams }],
    ["share_start", { params: shareParams, platform: "oopz" }],
    ["watch_start", { channelId: "ov1", liver: "ou2", volume: 80, frames }],
    ["watch_start", { channelId: "ov1", liver: "ou2", volume: 80, frames, platform: "oopz" }],
    ["voice_leave", undefined],
    ["voice_leave", { request: 42 }],
    ["voice_leave", { platform: "kook" }],
    ["voice_leave", { platform: "oopz" }],
  ]);

  nextError = JSON.stringify({ kind: "unauthorized", message: "OOPZ 共享 401" });
  await expect(api.shareStart(shareParams, "oopz")).rejects.toBeDefined();
  nextError = JSON.stringify({ kind: "unauthorized", message: "OOPZ 观看 401" });
  await expect(api.watchStart("ov1", "ou2", 80, frames, "oopz")).rejects.toBeDefined();
  nextError = JSON.stringify({ kind: "unauthorized", message: "OOPZ 离房 401" });
  await expect(api.voiceLeave("oopz")).rejects.toBeDefined();
  expect(oopzHits).toEqual(["OOPZ 共享 401", "OOPZ 观看 401", "OOPZ 离房 401"]);
  expect(kookHits).toEqual([]);

  nextError = JSON.stringify({ kind: "unauthorized", message: "KOOK 共享 401" });
  await expect(api.shareStart(shareParams, "kook")).rejects.toBeDefined();
  nextError = JSON.stringify({ kind: "unauthorized", message: "KOOK 观看 401" });
  await expect(api.watchStart("kv1", "ku2", 80, frames)).rejects.toBeDefined();
  expect(kookHits).toEqual(["KOOK 共享 401", "KOOK 观看 401"]);
  expect(oopzHits).toEqual(["OOPZ 共享 401", "OOPZ 观看 401", "OOPZ 离房 401"]);
});

test("服务器排序、文件夹更新与跨平台索引命令透传参数并隔离未认证回调", async () => {
  const kookHits: string[] = [];
  const oopzHits: string[] = [];
  setUnauthorizedHandler((m) => kookHits.push(m), () => 1);
  setOopzUnauthorizedHandler((m) => oopzHits.push(m), () => 2);

  const folders = [{ id: "f1", name: "组", color: 9408511, guildIds: ["g1", "g2"] }];
  await api.sortGuilds(folders);
  await api.sortGuilds(folders, "oopz");
  await api.updateGuildFolder("f1", "新名", 9408511, folders);
  await api.updateGuildFolder("f1", "域组", null, folders, "oopz");
  await api.railOrder("k:1|o:2");
  await api.setRailOrder("k:1|o:2", ["oopz:g:o1", "kook:g:k1"]);

  expect(calls.map((c) => [c.cmd, c.args])).toEqual([
    ["sort_guilds", { folders }],
    ["sort_guilds", { folders, platform: "oopz" }],
    ["update_guild_folder", { folderId: "f1", name: "新名", color: 9408511, folders }],
    ["update_guild_folder", { folderId: "f1", name: "域组", color: null, folders, platform: "oopz" }],
    ["rail_order", { scope: "k:1|o:2" }],
    ["set_rail_order", { scope: "k:1|o:2", order: ["oopz:g:o1", "kook:g:k1"] }],
  ]);

  nextError = JSON.stringify({ kind: "unauthorized", message: "OOPZ 排序 401" });
  await expect(api.sortGuilds(folders, "oopz")).rejects.toBeDefined();
  nextError = JSON.stringify({ kind: "unauthorized", message: "KOOK 改名 401" });
  await expect(api.updateGuildFolder("f1", "新名", null, folders)).rejects.toBeDefined();
  expect(oopzHits).toEqual(["OOPZ 排序 401"]);
  expect(kookHits).toEqual(["KOOK 改名 401"]);
});

test("活动状态偏好与状态命令按约定命名透传参数", async () => {
  const prefs = { enabled: true, detectGame: false, detectMusic: true };
  await api.activityPrefs();
  await api.setActivityPrefs(prefs);
  await api.activityStatus();
  await api.activityRunningProcesses();
  await api.activityCustomGames();
  await api.activitySaveCustomGame("code", "写代码");
  await api.activitySaveCustomGame("code", "保持隐藏改名", true);
  await api.activitySetCustomGameHidden("code", true);
  await api.activityDeleteCustomGame("code");

  expect(calls.map((c) => [c.cmd, c.args])).toEqual([
    ["activity_prefs", undefined],
    ["set_activity_prefs", { prefs }],
    ["activity_status", undefined],
    ["activity_running_processes", undefined],
    ["activity_custom_games", undefined],
    ["activity_save_custom_game", { processName: "code", displayName: "写代码" }],
    ["activity_save_custom_game", { processName: "code", displayName: "保持隐藏改名", preserveHidden: true }],
    ["activity_set_custom_game_hidden", { processName: "code", hidden: true }],
    ["activity_delete_custom_game", { processName: "code" }],
  ]);
});

test("userProfile 透传上下文并隔离多平台未认证回调", async () => {
  const kookHits: string[] = [];
  const oopzHits: string[] = [];
  setUnauthorizedHandler((m) => kookHits.push(m), () => 1);
  setOopzUnauthorizedHandler((m) => oopzHits.push(m), () => 2);

  await api.userProfile("1001");
  await api.userProfile("1001", { guildId: "g1" });
  await api.userProfile("hex-u1", { guildId: "area-1", platform: "oopz" });
  await api.userProfile("hex-u2", { platform: "oopz" });

  expect(calls.map((c) => [c.cmd, c.args])).toEqual([
    ["user_profile", { userId: "1001" }],
    ["user_profile", { userId: "1001", guildId: "g1" }],
    ["user_profile", { userId: "hex-u1", guildId: "area-1", platform: "oopz" }],
    ["user_profile", { userId: "hex-u2", platform: "oopz" }],
  ]);

  nextError = JSON.stringify({ kind: "unauthorized", message: "OOPZ 资料 401" });
  await expect(api.userProfile("hex-u1", { platform: "oopz" })).rejects.toBeDefined();
  nextError = JSON.stringify({ kind: "unauthorized", message: "KOOK 资料 401" });
  await expect(api.userProfile("1001")).rejects.toBeDefined();
  expect(oopzHits).toEqual(["OOPZ 资料 401"]);
  expect(kookHits).toEqual(["KOOK 资料 401"]);
});

test("KOOK 11 个频道与权限管理命令透传精确参数并走 KOOK 401 回调", async () => {
  const kookHits: string[] = [];
  const oopzHits: string[] = [];
  setUnauthorizedHandler((m) => kookHits.push(m), () => 1);
  setOopzUnauthorizedHandler((m) => oopzHits.push(m), () => 2);

  const createReq = { guildId: "g1", name: "新频道", type: 1, parentId: "cat1", private: true, privateRoleIds: [5] };
  const updateReq = { channelId: "c1", guildId: "g1", name: "改名", slowMode: 5000 };
  await api.kookChannelCreate(createReq);
  await api.kookChannelDetail("c1");
  await api.kookChannelUpdate(updateReq);
  await api.kookChannelSort("c1", 3, "cat2", "g1");
  await api.kookChannelSort("c1", 1, null);
  await api.kookChannelDelete("c1", "g1");
  await api.kookChannelPermsGet("c1");
  await api.kookChannelRoleCreate("c1", { roleId: 0 }, "g1");
  await api.kookChannelRoleCreate("c1", { userId: "u1" });
  await api.kookChannelRoleUpdate("c1", { roleId: 0 }, 0, 2048, "g1");
  await api.kookChannelRoleUpdate("c1", { userId: "u1" }, 2048, 0);
  await api.kookChannelRoleDelete("c1", { roleId: 5 }, "g1");
  await api.kookChannelRoleDelete("c1", { userId: "u1" });
  await api.kookChannelRoleSync("c1", "g1");
  await api.kookMemberSearch("g1", "alice", 2);
  await api.kookMemberSearch("g1", "");

  expect(calls.map((c) => [c.cmd, c.args])).toEqual([
    ["kook_channel_create", { req: createReq }],
    ["kook_channel_detail", { channelId: "c1" }],
    ["kook_channel_update", { req: updateReq }],
    ["kook_channel_sort", { channelId: "c1", level: 3, parentId: "cat2", guildId: "g1" }],
    ["kook_channel_sort", { channelId: "c1", level: 1 }],
    ["kook_channel_delete", { channelId: "c1", guildId: "g1" }],
    ["kook_channel_perms_get", { channelId: "c1" }],
    ["kook_channel_role_create", { channelId: "c1", roleId: 0, guildId: "g1" }],
    ["kook_channel_role_create", { channelId: "c1", userId: "u1" }],
    ["kook_channel_role_update", { channelId: "c1", allow: 0, deny: 2048, roleId: 0, guildId: "g1" }],
    ["kook_channel_role_update", { channelId: "c1", allow: 2048, deny: 0, userId: "u1" }],
    ["kook_channel_role_delete", { channelId: "c1", roleId: 5, guildId: "g1" }],
    ["kook_channel_role_delete", { channelId: "c1", userId: "u1" }],
    ["kook_channel_role_sync", { channelId: "c1", guildId: "g1" }],
    ["kook_member_search", { guildId: "g1", search: "alice", page: 2 }],
    ["kook_member_search", { guildId: "g1", search: "" }],
  ]);

  nextError = JSON.stringify({ kind: "unauthorized", message: "KOOK 频道 401" });
  await expect(api.kookChannelDetail("c1")).rejects.toBeDefined();
  expect(kookHits).toEqual(["KOOK 频道 401"]);
  expect(oopzHits).toEqual([]);
});

test("OOPZ 12 个分组与频道管理命令透传精确参数并走 OOPZ 401 回调", async () => {
  const kookHits: string[] = [];
  const oopzHits: string[] = [];
  setUnauthorizedHandler((m) => kookHits.push(m), () => 1);
  setOopzUnauthorizedHandler((m) => oopzHits.push(m), () => 2);

  const createReq = { area: "a1", name: "新语音", type: "VOICE" as const, groupId: "grp1", maxMember: 20 };
  const editReq = { area: "a1", channel: "ch1", name: "改名", accessControlEnabled: true, accessibleRoles: [101] };
  const batchGroups = [{ groupId: "grp1", channels: ["ch1", "ch2"] }];
  await api.oopzGroupCreate("a1", "新分类");
  await api.oopzGroupRename("a1", "grp1", "改名分类");
  await api.oopzGroupDelete("a1", "grp1");
  await api.oopzGroupDrag("a1", ["grp2", "grp1"]);
  await api.oopzChannelCreate(createReq);
  await api.oopzChannelCopy("a1", "ch1", "副本");
  await api.oopzChannelDelete("a1", "ch1");
  await api.oopzChannelDrag("a1", "ch1", ["ch2", "ch1"], "grp1");
  await api.oopzChannelDrag("a1", "ch1", ["ch1"], null);
  await api.oopzChannelDragsBatch("a1", batchGroups);
  await api.oopzChannelSettingGet("ch1", "a1");
  await api.oopzChannelSettingGet("ch1");
  await api.oopzChannelSettingEdit(editReq);
  await api.oopzPrivateMemberSearch("a1", "bob", 2);
  await api.oopzPrivateMemberSearch("a1", "");

  expect(calls.map((c) => [c.cmd, c.args])).toEqual([
    ["oopz_group_create", { area: "a1", name: "新分类" }],
    ["oopz_group_rename", { area: "a1", groupId: "grp1", name: "改名分类" }],
    ["oopz_group_delete", { area: "a1", groupId: "grp1" }],
    ["oopz_group_drag", { area: "a1", groups: ["grp2", "grp1"] }],
    ["oopz_channel_create", { req: createReq }],
    ["oopz_channel_copy", { area: "a1", channel: "ch1", name: "副本" }],
    ["oopz_channel_delete", { area: "a1", channel: "ch1" }],
    ["oopz_channel_drag", { area: "a1", channel: "ch1", channels: ["ch2", "ch1"], groupId: "grp1" }],
    ["oopz_channel_drag", { area: "a1", channel: "ch1", channels: ["ch1"] }],
    ["oopz_channel_drags_batch", { area: "a1", groups: batchGroups }],
    ["oopz_channel_setting_get", { channel: "ch1", area: "a1" }],
    ["oopz_channel_setting_get", { channel: "ch1" }],
    ["oopz_channel_setting_edit", { req: editReq }],
    ["oopz_private_member_search", { area: "a1", keyword: "bob", page: 2 }],
    ["oopz_private_member_search", { area: "a1", keyword: "" }],
  ]);

  nextError = JSON.stringify({ kind: "unauthorized", message: "OOPZ 频道 401" });
  await expect(api.oopzGroupCreate("a1", "x")).rejects.toBeDefined();
  expect(oopzHits).toEqual(["OOPZ 频道 401"]);
  expect(kookHits).toEqual([]);
});
