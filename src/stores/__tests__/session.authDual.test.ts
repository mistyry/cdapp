import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  VIEW,
  SEND,
  access,
  auto,
  calls,
  flush,
  hold,
  installSessionMocks,
  raw,
  reject,
  release,
  resetKookSession,
} from "./helpers/sessionFixture";

installSessionMocks();

const {
  session, setSession, selectGuild, selectChannel, enterVoice, logout, logoutAll,
  logoutKook, logoutOopz, loginKookComplete, enterWorkspace, openPlatformLogin,
  setOopzSession, enter, expire, expireOopz, boot,
} = await import("../session");
const { ui, setUi, currentKey, setStageCollapsed } = await import("../ui");
const vs = await import("../voice");
const mv = await import("../mediaViewer");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

test("仅 OOPZ 启动恢复进入就绪态且不发 KOOK 请求", async () => {
  auto.restore_session = () => ({ status: "none" });
  auto.oopz_restore_session = () => ({ status: "ready", me: { uid: "o1", pid: "1001", name: "OopzUser", avatar: "" } });
  auto.guilds = () => [];
  auto.dm_chats = () => ({ items: [], page: 1, pageTotal: 1, total: 0 });
  calls.length = 0;
  await boot();
  expect(session.phase).toBe("ready");
  expect(session.me).toBeNull();
  expect(session.oopz).toEqual({ uid: "o1", pid: "1001", name: "OopzUser", avatar: "" });
  expect(calls.some((c) => c.cmd === "me" || c.cmd === "guild_folders")).toBe(false);
  expect(calls.some((c) => (c.cmd === "guilds" || c.cmd === "gateway_start" || c.cmd === "dm_chats") && c.args?.platform !== "oopz")).toBe(false);
  expect(calls.some((c) => c.cmd === "guilds" && c.args?.platform === "oopz")).toBe(true);
  expect(calls.some((c) => c.cmd === "gateway_start" && c.args?.platform === "oopz")).toBe(true);
});

test("双平台启动恢复同时保留 KOOK 与 OOPZ 会话", async () => {
  auto.restore_session = () => ({ status: "ready", me: { id: "k1", username: "kooker" } });
  auto.oopz_restore_session = () => ({ status: "ready", me: { uid: "o1", pid: "1001", name: "oopzer", avatar: "" } });
  auto.guilds = () => [{ id: "A", name: "A" }];
  await boot();
  expect(session.phase).toBe("ready");
  expect(session.me?.id).toBe("k1");
  expect(session.oopz?.uid).toBe("o1");
});

test("OOPZ 启动网络失败进入 restore_failed，过期则进入登录页并提示", async () => {
  auto.restore_session = () => ({ status: "none" });
  auto.oopz_restore_session = () => reject("not_sent", "连接失败");
  await boot();
  expect(session.phase).toBe("restore_failed");

  auto.oopz_restore_session = () => ({ status: "expired", message: "签名已失效" });
  await boot();
  expect(session.phase).toBe("login");
  expect(session.oopzNotice).toContain("签名已失效");
});

test("登录页流程与单平台退出及全平台退出", async () => {
  await logout();
  auto.me = () => ({ id: "k1", username: "kooker" });
  auto.guilds = () => [{ id: "A", name: "A" }];
  expect(await loginKookComplete()).toBe(true);
  expect(session.phase).toBe("login");
  expect(session.me?.name).toBe("kooker");

  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  expect(session.phase).toBe("ready");
  expect(session.me?.id).toBe("k1");
  expect(session.oopz?.uid).toBe("o1");
  expect(calls.some((c) => c.cmd === "gateway_start")).toBe(true);

  const gwBefore = calls.filter((c) => c.cmd === "gateway_start").length;
  openPlatformLogin("oopz");
  expect(session.phase).toBe("login");
  expect(session.loginTarget).toBe("oopz");
  await enterWorkspace();
  expect(session.phase).toBe("ready");
  expect(calls.filter((c) => c.cmd === "gateway_start").length).toBe(gwBefore);

  await logoutKook();
  expect(session.phase).toBe("ready");
  expect(session.me).toBeNull();
  expect(session.oopz?.uid).toBe("o1");

  await logoutOopz();
  expect(session.phase).toBe("login");
  expect(session.oopz).toBeNull();

  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  expect(session.phase).toBe("ready");
  await logoutAll();
  expect(session.phase).toBe("login");
  expect(session.oopz).toBeNull();
  expect(calls.some((c) => c.cmd === "oopz_logout")).toBe(true);
});

test("单平台 401 不影响另一平台", async () => {
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  const { api } = await import("../../lib/api");
  auto.oopz_login_password = () => reject("unauthorized", "OOPZ 失效");
  await expect(api.oopzLoginPassword("13800138000", "+86", "pass")).rejects.toMatchObject({ kind: "unauthorized" });
  expect(session.phase).toBe("ready");
  expect(session.me?.id).toBe("me");

  await selectGuild("A");
  auto.messages = () => reject("unauthorized", "KOOK 失效");
  setSession("messages", {});
  await selectChannel("A-t2");
  expect(session.phase).toBe("ready");
  expect(session.me).toBeNull();
  expect(session.oopz?.uid).toBe("o1");
  expect(session.notice).toContain("KOOK 失效");
});

test("openPlatformLogin 仅关闭设置页并完整保留 KOOK UI 上下文", async () => {
  await logout();
  auto.guilds = () => [{ id: "A", name: "A" }];
  await enter({ id: "me", username: "me" });
  await selectChannel("A-t2");
  setUi("drafts", currentKey(), "draft");
  setUi("replies", currentKey(), { id: "r1", author: "u", text: "hi" });
  setUi("staged", currentKey(), [{ id: "f1", channelId: "A-t2", name: "a.txt", size: 10, image: false }]);
  setStageCollapsed(true);
  setUi("settings", "account");

  openPlatformLogin("oopz");
  expect(session.phase).toBe("login");
  expect(session.loginTarget).toBe("oopz");
  expect(ui.settings).toBeNull();
  expect(ui.view).toBe("A");
  expect(ui.target).toEqual({ kind: "channel", guildId: "A", channelId: "A-t2" });
  expect(ui.lastChannel.A).toBe("A-t2");
  expect(ui.drafts["channel:A-t2"]).toBe("draft");
  expect(ui.replies["channel:A-t2"]?.id).toBe("r1");
  expect(ui.staged["channel:A-t2"]?.length).toBe(1);
  expect(ui.stageCollapsed).toBe(true);

  await enterWorkspace();
  expect(session.phase).toBe("ready");
  expect(ui.drafts["channel:A-t2"]).toBe("draft");
  expect(ui.stageCollapsed).toBe(true);

  calls.length = 0;
  setStageCollapsed(false);
  expect(calls.some((c) => c.cmd === "set_account_state" && c.args.key === "stageCollapsed" && c.args.value === false)).toBe(true);
});

test("boot 一端过期且另一端网络异常时进入 restore_failed", async () => {
  auto.restore_session = () => ({ status: "expired", message: "KOOK 过期" });
  auto.oopz_restore_session = () => reject("not_sent", "OOPZ 断网");
  await boot();
  expect(session.phase).toBe("restore_failed");
  expect(session.oopzNotice).toBe("OOPZ 断网");

  auto.restore_session = () => reject("not_sent", "KOOK 断网");
  auto.oopz_restore_session = () => ({ status: "expired", message: "OOPZ 过期" });
  await boot();
  expect(session.phase).toBe("restore_failed");
  expect(session.oopzNotice).toBe("登录已失效：OOPZ 过期");
});

test("logoutKook 在 OOPZ 在线时保留设置页，仅登录 KOOK 时关闭设置页并回登录页", async () => {
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  setUi("settings", "account");
  await logoutKook();
  expect(session.phase).toBe("ready");
  expect(session.me).toBeNull();
  expect(ui.settings).toBe("account");

  await logoutOopz();
  await logout();
  setSession({
    phase: "ready", me: { id: "me", name: "me", online: true },
    guilds: [{ id: "A", name: "A", groups: [] }],
  });
  setUi("settings", "account");
  await logoutKook();
  expect(session.phase).toBe("login");
  expect(ui.settings).toBeNull();
});

test("expiredNotice 去重不出现重复登录已失效前缀", async () => {
  auto.restore_session = () => ({ status: "expired", message: "登录已失效：请重新登录" });
  auto.oopz_restore_session = () => ({ status: "expired", message: "登录已失效" });
  await boot();
  expect(session.notice).toBe("登录已失效：请重新登录");
  expect(session.oopzNotice).toBe("登录已失效");

  setSession({
    phase: "ready", me: { id: "me", name: "me", online: true },
    guilds: [{ id: "A", name: "A", groups: [] }],
  });
  await selectGuild("A");
  auto.messages = () => reject("unauthorized", "登录已失效：会话无效");
  setSession("messages", {});
  await selectChannel("A-t2");
  expect(session.notice).toBe("登录已失效：会话无效");

  setSession({
    phase: "ready", me: { id: "me", name: "me", online: true },
    oopz: { uid: "o1", pid: "1001", name: "oopzer", avatar: "" },
    guilds: [{ id: "A", name: "A", groups: [] }],
  });
  await selectGuild("A");
  setSession("messages", {});
  await selectChannel("A-t2");
  expect(session.notice).toBe("登录已失效：会话无效");
  expect(session.error).toBe("KOOK 登录已失效：会话无效");
});

test("loginKookComplete 与 enterWorkspace 并发时串行启动网关与加载服务器", async () => {
  await logout();
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  hold.add("me");
  auto.guilds = () => [{ id: "A", name: "A" }];

  const loginP = loginKookComplete();
  const enterP = enterWorkspace();
  release("me", { id: "k1", username: "kooker" });

  expect(await loginP).toBe(true);
  await enterP;
  expect(session.phase).toBe("ready");
  expect(session.me?.id).toBe("k1");
  expect(calls.some((c) => c.cmd === "gateway_start")).toBe(true);
  expect(session.guilds.map((g) => g.id)).toEqual(["A"]);
});

test("openPlatformLogin 后触发 expire 清理僵尸 KOOK 会话并保留登录目标与 OOPZ 状态", async () => {
  await logout();
  auto.guilds = () => [];
  await enter({ id: "k1", username: "kooker" });
  openPlatformLogin("oopz");
  expect(session.phase).toBe("login");
  expect(session.loginTarget).toBe("oopz");
  expect(session.me?.id).toBe("k1");

  calls.length = 0;
  expire("会话已失效");
  expect(session.phase).toBe("login");
  expect(session.loginTarget).toBe("oopz");
  expect(session.me).toBeNull();
  expect(session.oopz).toBeNull();
  expect(session.notice).toBe("登录已失效：会话已失效");
  expect(session.error).toBe("KOOK 登录已失效：会话已失效");
  expect(calls.filter((c) => c.cmd === "voice_leave").map((c) => c.args)).toEqual([undefined]);

  await enterWorkspace();
  expect(session.phase).toBe("login");
  expect(session.me).toBeNull();

  await logout();
  await enter({ id: "k2", username: "kooker2" });
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  openPlatformLogin("oopz");
  calls.length = 0;
  expire("凭据过期");
  expect(session.phase).toBe("login");
  expect(session.loginTarget).toBe("oopz");
  expect(session.me).toBeNull();
  expect(session.oopz?.uid).toBe("o1");
  expect(session.notice).toBe("登录已失效：凭据过期");
  expect(session.error).toBe("KOOK 登录已失效：凭据过期");
  expect(calls.filter((c) => c.cmd === "voice_leave").map((c) => c.args)).toEqual([{ platform: "kook" }]);

  await enterWorkspace();
  expect(session.phase).toBe("ready");
  expect(session.me).toBeNull();
  expect(session.oopz?.uid).toBe("o1");
});

test("boot 单端就绪且另一端网络失败时在 session.error 可见提示", async () => {
  auto.restore_session = () => ({ status: "ready", me: { id: "k1", username: "kooker" } });
  auto.oopz_restore_session = () => reject("not_sent", "OOPZ 断网");
  auto.guilds = () => [];
  await boot();
  expect(session.phase).toBe("ready");
  expect(session.me?.id).toBe("k1");
  expect(session.oopzNotice).toBe("OOPZ 断网");
  expect(session.error).toBe("OOPZ 登录恢复失败：OOPZ 断网");

  auto.restore_session = () => reject("not_sent", "KOOK 断网");
  auto.oopz_restore_session = () => ({ status: "ready", me: { uid: "o1", pid: "1001", name: "oopzer", avatar: "" } });
  await boot();
  expect(session.phase).toBe("ready");
  expect(session.me).toBeNull();
  expect(session.oopz?.uid).toBe("o1");
  expect(session.notice).toBe("KOOK 断网");
  expect(session.error).toBe("KOOK 登录恢复失败：KOOK 断网");
});

test("双登状态下 KOOK expire 保留设置页状态并在动态页补拉自定义列表", async () => {
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  setUi("settings", "account");
  calls.length = 0;
  expire("会话已过期");
  expect(session.phase).toBe("ready");
  expect(session.me).toBeNull();
  expect(session.oopz?.uid).toBe("o1");
  expect(ui.settings).toBe("account");
  expect(session.error).toBe("KOOK 登录已失效：会话已过期");
  expect(calls.some((c) => c.cmd === "activity_custom_games")).toBe(false);

  setSession({
    phase: "ready",
    me: { id: "k2", name: "k2", online: true },
    oopz: { uid: "o1", pid: "1001", name: "oopzer", avatar: "" },
  });
  setUi("settings", "activity");
  calls.length = 0;
  expire("会话已过期");
  await flush();
  expect(ui.settings).toBe("activity");
  expect(calls.some((c) => c.cmd === "activity_custom_games")).toBe(true);
});

test("logoutOopz 仅在退出回登录页时重置语音状态，双登时不影响 KOOK 语音", async () => {
  await logout();
  auto.restore_session = () => ({ status: "none" });
  auto.oopz_restore_session = () => ({ status: "ready", me: { uid: "o1", pid: "1001", name: "oopzer", avatar: "" } });
  await boot();
  await vs.startMicTest();
  expect(vs.micTest.on).toBe(true);

  calls.length = 0;
  await logoutOopz();
  await flush();
  expect(session.phase).toBe("login");
  expect(session.oopz).toBeNull();
  expect(vs.micTest.on).toBe(false);
  expect(calls.some((c) => c.cmd === "mic_test" && c.args.on === false)).toBe(true);

  await logout();
  setSession({
    phase: "ready",
    me: { id: "me", name: "me", online: true },
    oopz: { uid: "o1", pid: "1001", name: "oopzer", avatar: "" },
    guilds: [{ id: "A", name: "A", groups: [] }],
  });
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  expect(vs.voice.channelId).toBe("V1");
  calls.length = 0;
  await logoutOopz();
  expect(session.phase).toBe("ready");
  expect(session.oopz).toBeNull();
  expect(session.me?.id).toBe("me");
  expect(vs.voice.channelId).toBe("V1");
  expect(vs.voice.phase).toBe("connecting");
  expect(calls.some((c) => c.cmd === "voice_leave")).toBe(false);
});

test("双登打开 login 弹窗时保留 OOPZ 工作区与语音，单端 OOPZ 在 login 阶段退出或失效均执行全量清理", async () => {
  await logout();
  auto.me = () => ({ id: "k1", username: "kooker" });
  auto.guilds = ({ platform } = {}) =>
    platform === "oopz" ? [{ id: "og1", name: "Oopz" }] : [{ id: "kg1", name: "Kook" }];
  auto.channels = ({ guildId }) =>
    guildId === "og1" ? [raw("ov1", "开黑", 2)] : [raw("kt1", "综合", 1)];
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: VIEW | SEND | (1 << 15) });
  auto.voice_join = () => 9;

  await enter({ id: "k1", username: "kooker" });
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await flush();
  await flush();
  await selectGuild("og1");
  await enterVoice("ov1");
  expect(vs.voice.channelId).toBe("ov1");
  expect(vs.voicePlatform()).toBe("oopz");

  openPlatformLogin("kook");
  calls.length = 0;
  expire("KOOK 已过期");
  expect(session.phase).toBe("login");
  expect(session.loginTarget).toBe("kook");
  expect(session.oopz?.uid).toBe("o1");
  expect(session.guilds.map((g) => g.id)).toEqual(["og1"]);
  expect(vs.voice.channelId).toBe("ov1");
  expect(calls.some((c) => c.cmd === "voice_leave")).toBe(false);

  await enterWorkspace();
  expect(session.phase).toBe("ready");
  expect(vs.voice.channelId).toBe("ov1");

  openPlatformLogin("kook");
  calls.length = 0;
  expireOopz("OOPZ 失效");
  await flush();
  expect(session.phase).toBe("login");
  expect(session.loginTarget).toBe("kook");
  expect(session.oopz).toBeNull();
  expect(session.guilds).toEqual([]);
  expect(vs.voice.channelId).toBe("");
  expect(calls.filter((c) => c.cmd === "voice_leave").map((c) => c.args)).toEqual([{ platform: "oopz" }]);

  setOopzSession({ uid: "o2", pid: "1002", name: "oopzer2", avatar: "" });
  await enterWorkspace();
  await selectGuild("og1");
  await vs.startMicTest();
  expect(vs.micTest.on).toBe(true);
  openPlatformLogin("kook");
  calls.length = 0;
  await logoutOopz();
  await flush();
  expect(session.phase).toBe("login");
  expect(session.oopz).toBeNull();
  expect(session.guilds).toEqual([]);
  expect(vs.micTest.on).toBe(false);
  expect(calls.some((c) => c.cmd === "mic_test" && c.args.on === false)).toBe(true);
});

test("OOPZ 登录清除 agoraFallback 且旧 kook 降噪偏好自动映射为 agora", async () => {
  vs.setAgoraFallback(true);
  setOopzSession({ uid: "o9", pid: "1009", name: "oopzer9", avatar: "" });
  expect(vs.agoraFallback()).toBe(false);

  auto.audio_prefs = () => ({ input: null, output: null, gain: 100, master: 100, effectVolume: 100, effectsOff: [], muted: false, deafened: false, denoise: true, denoiseMode: "kook" });
  await vs.loadAudioPrefs();
  expect(vs.denoiseMode()).toBe("agora");

  auto.audio_prefs = () => ({ input: null, output: null, gain: 100, master: 100, effectVolume: 100, effectsOff: [], muted: false, deafened: false, denoise: true, denoiseMode: "rnnoise" });
  await vs.loadAudioPrefs();
  expect(vs.denoiseMode()).toBe("rnnoise");
});

test("openPlatformLogin 与 logoutOopz/clearOopzData 关闭查看器并暂停活跃音频", async () => {
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();

  let paused1 = 0;
  mv.claimActiveAudio("a-login", () => { paused1++; });
  mv.openViewer([{ kind: "image", src: "https://img.kookapp.cn/assets/a.png" }], 0);
  expect(mv.viewer.open).toBe(true);
  expect(mv.activeAudioId()).toBe("a-login");

  openPlatformLogin("oopz");
  expect(mv.viewer.open).toBe(false);
  expect(paused1).toBe(1);
  expect(mv.activeAudioId()).toBeNull();

  await enterWorkspace();
  let paused2 = 0;
  mv.claimActiveAudio("a-oopz", () => { paused2++; });
  mv.openViewer([{ kind: "image", src: "https://imimagecdn.oopz.cn/im/b.webp" }], 0);
  expect(mv.viewer.open).toBe(true);
  expect(mv.activeAudioId()).toBe("a-oopz");

  await logoutOopz();
  expect(mv.viewer.open).toBe(false);
  expect(paused2).toBe(1);
  expect(mv.activeAudioId()).toBeNull();
});
