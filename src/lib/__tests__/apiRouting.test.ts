import { beforeEach, expect, mock, test } from "bun:test";

type Call = { cmd: string; args: unknown; options?: { headers?: Record<string, string> } };
const calls: Call[] = [];
let nextError: unknown = null;

class MockChannel {}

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

const { api, setOopzUnauthorizedHandler, setUnauthorizedHandler } = await import("../api");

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
