import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  auto,
  calls,
  flush,
  hold,
  installSessionMocks,
  pending,
  reject,
  release,
  resetKookSession,
} from "./helpers/sessionFixture";

installSessionMocks();

const {
  session, setSession, selectGuild, selectChannel, logout, enter, boot, skipRestore, loadGuilds,
} = await import("../session");
const { ui, setUi } = await import("../ui");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

test("退出登录后旧登录的迟到结果不写回", async () => {
  await logout();
  hold.add("guilds");
  auto.me = () => ({ id: "me", username: "me" });
  const p = enter();
  await flush();
  await logout();
  release("guilds", [{ id: "A", name: "A" }]);
  await p;
  expect(session.phase).toBe("login");
  expect(session.guilds).toEqual([]);
  expect(ui.target.kind).toBe("none");
});

test("无保存凭据时进入登录页", async () => {
  auto.restore_session = () => ({ status: "none" });
  await boot();
  expect(session.phase).toBe("login");
  expect(session.notice).toBeNull();
});

test("重启恢复成功后进入并加载服务器", async () => {
  auto.restore_session = () => ({ status: "ready", me: { id: "u1", username: "u1" } });
  auto.guilds = () => [{ id: "A", name: "A" }];
  await boot();
  expect(session.phase).toBe("ready");
  expect(session.me?.id).toBe("u1");
  expect(ui.target).toEqual({ kind: "channel", guildId: "A", channelId: "A-t1" });
});

test("无网络启动保留凭据，可重试或改为扫码", async () => {
  auto.restore_session = () => reject("not_sent", "连接失败");
  calls.length = 0;
  await boot();
  expect(session.phase).toBe("restore_failed");
  expect(calls.some((c) => c.cmd === "logout")).toBe(false);
  auto.restore_session = () => ({ status: "ready", me: { id: "u1" } });
  auto.guilds = () => [];
  await boot();
  expect(session.phase).toBe("ready");
  await logout();
  auto.restore_session = () => reject("uncertain");
  await boot();
  skipRestore();
  expect(session.phase).toBe("login");
});

test("恢复时凭据失效进入登录页并提示原因", async () => {
  auto.restore_session = () => ({ status: "expired", message: "请重新登录" });
  await boot();
  expect(session.phase).toBe("login");
  expect(session.notice).toContain("请重新登录");
});

test("恢复期间放弃恢复，迟到结果不进入旧会话", async () => {
  hold.add("restore_session");
  const b = boot();
  skipRestore();
  release("restore_session", { status: "ready", me: { id: "u1" } });
  await b;
  expect(session.phase).toBe("login");
  expect(session.me).toBeNull();
});

test("任一请求返回凭据失效时回到登录页并清空账号数据", async () => {
  await selectGuild("A");
  auto.messages = () => reject("unauthorized", "请重新登录");
  setSession("messages", {});
  await selectChannel("A-t2");
  expect(session.phase).toBe("login");
  expect(session.me).toBeNull();
  expect(session.guilds).toEqual([]);
  expect(ui.target).toEqual({ kind: "none" });
  expect(session.notice).toContain("登录已失效");
});

test("凭据失效后迟到的结果不写回", async () => {
  const { send } = await import("../session");
  await selectGuild("A");
  hold.add("send_message");
  send(ui.target, "hi");
  auto.messages = () => reject("unauthorized");
  setSession("messages", {});
  await selectChannel("A-t2");
  release("send_message", { msg_id: "m1", msg_timestamp: 1 });
  await flush();
  expect(session.messages).toEqual({});
  expect(session.outbox).toEqual({});
});

test("其他接口错误不结束登录", async () => {
  await selectGuild("A");
  auto.messages = () => reject("rejected", "无权限");
  setSession("messages", {});
  await selectChannel("A-t2");
  expect(session.phase).toBe("ready");
});

test("登录后取用户失败回到登录页并说明原因", async () => {
  await logout();
  auto.me = () => reject("not_sent", "连接失败");
  await enter();
  expect(session.phase).toBe("login");
  expect(session.notice).toContain("连接失败");
});

test("服务器列表加载失败可见且可重试", async () => {
  await logout();
  auto.guilds = () => reject("not_sent");
  await enter({ id: "u1" });
  expect(session.phase).toBe("ready");
  expect(session.loadFailed).toBe(true);
  auto.guilds = () => [{ id: "A", name: "A" }];
  await loadGuilds();
  expect(session.loadFailed).toBe(false);
  expect(ui.view).toBe("A");
});

test("退出后重新登录，旧账号的进入流程不写回", async () => {
  await logout();
  hold.add("me");
  const old = enter();
  await logout();
  auto.guilds = () => [];
  await enter({ id: "u2" });
  release("me", { id: "u1" });
  await old;
  expect(session.me?.id).toBe("u2");
});

test("旧登录的迟到 401 不结束新登录", async () => {
  await logout();
  auto.guilds = () => [];
  await enter({ id: "u1" });
  hold.add("reaction");
  const { api } = await import("../../lib/api");
  const late = api.reaction("m", "e", true).catch(() => {});
  await logout();
  await enter({ id: "u2" });
  const i = pending.findIndex((p) => p.cmd === "reaction");
  pending.splice(i, 1)[0].resolve(Promise.reject({ kind: "unauthorized", message: "x" }));
  await late;
  expect(session.phase).toBe("ready");
  expect(session.me?.id).toBe("u2");
});

test("凭据失效时退出语音", async () => {
  await selectGuild("A");
  auto.messages = () => reject("unauthorized");
  setSession("messages", {});
  await selectChannel("A-t2");
  expect(calls.some((c) => c.cmd === "voice_leave")).toBe(true);
});

test("退出登录关闭设置页", async () => {
  setUi("settings", "account");
  await logout();
  expect(ui.settings).toBeNull();
  expect(calls.some((c) => c.cmd === "logout")).toBe(true);
});
