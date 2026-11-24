import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  auto,
  calls,
  flush,
  hold,
  installSessionMocks,
  peer,
  pending,
  release,
  resetKookSession,
} from "./helpers/sessionFixture";

installSessionMocks();

const { setSession, logout, onGatewayStatus, networkBack } = await import("../session");
const vs = await import("../voice");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const ev = (generation: number, event: import("../voice").VoiceEvent, channelId = "V1") =>
  vs.onVoiceEvent({ generation, channelId, event });

test("语音会话：加入后按事件更新成员，已在该频道时不重复加入", async () => {
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  expect(vs.voice).toMatchObject({ channelId: "V1", generation: 1, phase: "connecting" });
  ev(1, { type: "joined", me: peer("me"), peers: [peer("u1")] });
  ev(1, { type: "state", phase: "connected" });
  expect(vs.voice.phase).toBe("connected");
  ev(1, { type: "peer_joined", peer: peer("u2") });
  ev(1, { type: "peer_joined", peer: peer("u2") });
  ev(1, { type: "peer_changed", patch: { id: "u1", micOff: true } });
  ev(1, { type: "peer_left", id: "u2" });
  expect(vs.voice.peers.map((p) => [p.id, p.micOff])).toEqual([["u1", true]]);
  await vs.joinVoice("V1");
  expect(calls.filter((c) => c.cmd === "voice_join").length).toBe(1);
});

test("加入后记录本人的 permissionSay=false 状态", async () => {
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  ev(1, { type: "joined", me: peer("me", { permissionSay: false }), peers: [] });
  expect(vs.voice.me?.permissionSay).toBe(false);
});

test("语音会话：切换频道后旧会话的迟到事件被忽略", async () => {
  auto.voice_join = ({ channelId }) => (channelId === "V1" ? 1 : 2);
  await vs.joinVoice("V1");
  ev(1, { type: "state", phase: "connected" });
  await vs.joinVoice("V2");
  expect(vs.voice).toMatchObject({ channelId: "V2", generation: 2, phase: "connecting" });
  ev(1, { type: "state", phase: "disconnected", reason: "left" });
  ev(1, { type: "joined", me: peer("me"), peers: [peer("old")] });
  expect(vs.voice).toMatchObject({ channelId: "V2", phase: "connecting", peers: [] });
  ev(2, { type: "state", phase: "connected" }, "V2");
  expect(vs.voice.phase).toBe("connected");
});

test("语音会话：加入返回前的事件暂存，按返回的代次过滤", async () => {
  hold.add("voice_join");
  const p = vs.joinVoice("V1");
  await flush();
  ev(4, { type: "state", phase: "disconnected", reason: "replaced" });
  ev(5, { type: "joined", me: peer("me"), peers: [] });
  ev(5, { type: "state", phase: "connected" });
  release("voice_join", 5);
  await p;
  expect(vs.voice).toMatchObject({ generation: 5, phase: "connected", reason: null });
  expect(vs.voice.me?.id).toBe("me");
});

test("语音会话：连续加入时先返回的较新结果不被较早的结果覆盖", async () => {
  hold.add("voice_join");
  const a = vs.joinVoice("V1");
  const b = vs.joinVoice("V2");
  await flush();
  release("voice_join", 2, (x) => x.channelId === "V2");
  await b;
  release("voice_join", 1, (x) => x.channelId === "V1");
  await a;
  expect(vs.voice).toMatchObject({ channelId: "V2", generation: 2 });
});

test("语音会话：被替换后显示原因且不自动重新加入", async () => {
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  ev(1, { type: "state", phase: "connected" });
  ev(1, { type: "state", phase: "disconnected", reason: "replaced" });
  await flush();
  expect(vs.voice).toMatchObject({ phase: "disconnected", reason: "replaced", channelId: "V1" });
  expect(vs.voiceStatusText()).toBe("已在其他设备加入语音");
  expect(calls.filter((c) => c.cmd === "voice_join").length).toBe(1);
  vs.dismissVoice();
  expect(vs.voice.phase).toBe("idle");
});

test("语音会话：重连与断开时显示原因并清空成员", async () => {
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  ev(1, { type: "state", phase: "reconnecting", message: "网络中断" });
  expect(vs.voice).toMatchObject({ phase: "reconnecting", message: "网络中断" });
  ev(1, { type: "state", phase: "disconnected", reason: "lost", message: "语音连接已断开" });
  expect(vs.voice).toMatchObject({ phase: "disconnected", reason: "lost", peers: [] });
});

test("语音会话：退出后不再处理旧会话事件", async () => {
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  await vs.leaveVoice();
  expect(calls.some((c) => c.cmd === "voice_leave")).toBe(true);
  expect(vs.voice.phase).toBe("idle");
  ev(1, { type: "state", phase: "connected" });
  expect(vs.voice.phase).toBe("idle");
});

test("加入在途时退出：请求序号让后端拒绝迟到的加入", async () => {
  hold.add("voice_join");
  const p = vs.joinVoice("V1");
  await vs.leaveVoice();
  await flush();
  const join = calls.find((c) => c.cmd === "voice_join")!;
  const leave = calls.find((c) => c.cmd === "voice_leave")!;
  expect(typeof join.args.request).toBe("number");
  expect(leave.args.request).toBeGreaterThan(join.args.request);
  pending.splice(0).forEach((x) => x.resolve(Promise.reject({ kind: "cancelled", message: "已取消" })));
  await p;
  expect(vs.voice.phase).toBe("idle");
});

test("语音会话：快速切换时被取代的加入返回取消，不显示失败", async () => {
  hold.add("voice_join");
  const a = vs.joinVoice("V1");
  const b = vs.joinVoice("V2");
  await flush();
  const [ra, rb] = calls.filter((c) => c.cmd === "voice_join").map((c) => c.args.request);
  expect(rb).toBeGreaterThan(ra);
  release("voice_join", 2, (x) => x.channelId === "V2");
  release("voice_join", Promise.reject({ kind: "cancelled", message: "已取消" }), (x) => x.channelId === "V1");
  await Promise.all([a, b]);
  expect(vs.voice).toMatchObject({ channelId: "V2", generation: 2 });
});

test("语音会话：加入被拒绝时显示失败原因", async () => {
  auto.voice_join = () => Promise.reject({ kind: "rejected", message: "没有权限" });
  await vs.joinVoice("V1");
  expect(vs.voice).toMatchObject({ phase: "disconnected", reason: "join_failed", message: "没有权限" });
});

test("语音会话：加入在途时退出登录，迟到的结果不恢复语音", async () => {
  hold.add("voice_join");
  const p = vs.joinVoice("V1");
  await flush();
  await logout();
  release("voice_join", 1);
  await p;
  expect(vs.voice.phase).toBe("idle");
});

test("连接恢复：显示链路质量与重连次数", async () => {
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  ev(1, { type: "state", phase: "connected" });
  ev(1, { type: "link", quality: "fair", down: { packets: 1, lost: 0, late: 0, overflow: 0, underruns: 0, depthMs: 80 } });
  expect(vs.qualityText()).toBe("一般");
  ev(1, { type: "state", phase: "reconnecting", message: "网络中断", attempt: 2, max: 3, retry_in_ms: 2000 });
  expect(vs.voice).toMatchObject({ phase: "reconnecting", attempt: 2, maxAttempts: 3, quality: null });
  expect(vs.voiceStatusText()).toBe("正在重连，第 2/3 次");
  expect(vs.voice.retryAt! - Date.now()).toBeGreaterThan(1000);
  ev(1, { type: "state", phase: "connected" });
  expect(vs.voice).toMatchObject({ phase: "connected", attempt: 0, retryAt: null });
});

test("连接恢复：重建次数用尽后可以重新加入，并沿用静音与耳机状态", async () => {
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  ev(1, { type: "state", phase: "connected" });
  await vs.setDeafened(true);
  ev(1, { type: "output", deafened: true, active: false });
  ev(1, { type: "mic", status: "muted", muted: true });
  ev(1, { type: "state", phase: "disconnected", reason: "lost", message: "语音连接已断开" });
  expect(vs.voiceStatusText()).toBe("语音连接已断开");
  expect(vs.canRejoin()).toBe(true);
  calls.length = 0;
  auto.voice_join = () => 2;
  await vs.rejoinVoice();
  const join = calls.find((c) => c.cmd === "voice_join")!;
  expect(join.args).toMatchObject({ channelId: "V1", audio: { muted: true, deafened: true } });
  expect(vs.voice).toMatchObject({ channelId: "V1", generation: 2, phase: "connecting" });
  expect(vs.canRejoin()).toBe(false);
});

test("连接恢复：被替换或登录失效后不重新加入，也不唤醒", async () => {
  for (const reason of ["replaced", "unauthorized"] as const) {
    auto.voice_join = () => 1;
    await vs.leaveVoice();
    await vs.joinVoice("V1");
    ev(1, { type: "state", phase: "connected" });
    calls.length = 0;
    ev(1, { type: "state", phase: "disconnected", reason });
    expect(vs.voice.phase).toBe("disconnected");
    expect(vs.canRejoin()).toBe(false);
    expect(vs.voice.attempt).toBe(0);
    await vs.rejoinVoice();
    vs.voiceNetworkBack();
    await flush();
    expect(calls.filter((c) => c.cmd === "voice_join" || c.cmd === "voice_wake")).toEqual([]);
  }
});

test("连接恢复：网络恢复与网关重连时唤醒语音会话", async () => {
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  ev(1, { type: "state", phase: "connected" });
  calls.length = 0;
  networkBack();
  onGatewayStatus({ state: "ready", kind: "resumed" });
  await flush();
  expect(calls.filter((c) => c.cmd === "voice_wake").length).toBe(2);
  ev(1, { type: "state", phase: "reconnecting", attempt: 1, max: 3, retry_in_ms: 1000 });
  networkBack();
  await flush();
  expect(calls.filter((c) => c.cmd === "voice_wake").length).toBe(3);
  onGatewayStatus({ state: "ready", kind: "rebuilt" });
  await flush();
  expect(calls.filter((c) => c.cmd === "voice_wake").length).toBe(4);
  onGatewayStatus({ state: "ready", kind: "new" });
  await flush();
  expect(calls.filter((c) => c.cmd === "voice_wake").length).toBe(4);
});

test("被移出语音频道显示原因，不提供重新加入", async () => {
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  ev(1, { type: "state", phase: "connected" });
  ev(1, { type: "state", phase: "disconnected", reason: "kicked" });
  expect(vs.voiceStatusText()).toBe("已被管理员移出语音频道");
  expect(vs.canRejoin()).toBe(false);
});
