import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  auto,
  calls,
  flush,
  hold,
  installSessionMocks,
  peer,
  release,
  resetKookSession,
} from "./helpers/sessionFixture";

installSessionMocks();

const { setSession, logout } = await import("../session");
const vs = await import("../voice");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const ev = (generation: number, event: import("../voice").VoiceEvent, channelId = "V1") =>
  vs.onVoiceEvent({ generation, channelId, event });

test("麦克风：默认开启，静音后电平归零，操作失败时提示", async () => {
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  expect(calls.find((c) => c.cmd === "voice_join")!.args.audio.muted).toBe(false);
  ev(1, { type: "state", phase: "connected" });
  ev(1, { type: "mic", status: "starting", muted: false });
  ev(1, { type: "mic", status: "active", muted: false, device: "内置麦克风" });
  ev(1, { type: "mic_level", level: 40 });
  expect(vs.mic).toMatchObject({ status: "active", device: "内置麦克风", level: 40, muted: false });
  await vs.toggleMic();
  expect(calls.find((c) => c.cmd === "voice_set_mic")!.args).toEqual({ generation: 1, paused: true });
  expect(vs.mic.muted).toBe(true);
  ev(1, { type: "mic", status: "muted", muted: true });
  expect(vs.mic).toMatchObject({ status: "muted", level: 0 });
  ev(1, { type: "mic_level", level: 80 });
  expect(vs.mic.level).toBe(0);
  auto.voice_set_mic = () => Promise.reject({ kind: "rejected", message: "服务端拒绝" });
  await vs.toggleMic();
  expect(vs.mic.busy).toBe(false);
  expect(vs.mic.message).toBeTruthy();
});

test("麦克风：静音失败时以后端事件为准并显示原因", async () => {
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  ev(1, { type: "state", phase: "connected" });
  ev(1, { type: "mic", status: "active", muted: false, device: "d" });
  auto.voice_set_mic = () => {
    ev(1, { type: "mic", status: "muted", muted: true });
    return Promise.reject({ kind: "rejected", message: "暂停推流失败" });
  };
  await vs.setMuted(true);
  expect(vs.mic).toMatchObject({ status: "muted", muted: true, busy: false });
  expect(vs.mic.message).toBe("暂停推流失败");
});

test("麦克风：取消静音失败时保持静音", async () => {
  auto.voice_join = () => 1;
  await vs.setMuted(true);
  await vs.joinVoice("V1");
  ev(1, { type: "state", phase: "connected" });
  ev(1, { type: "mic", status: "muted", muted: true });
  auto.voice_set_mic = () => Promise.reject({ kind: "rejected", message: "恢复推流失败" });
  const p = vs.setMuted(false);
  ev(1, { type: "mic", status: "muted", muted: true, message: "恢复推流失败" });
  await p;
  expect(vs.mic).toMatchObject({ status: "muted", muted: true });
});

test("麦克风：加入期间静音，加入完成后发送一次", async () => {
  hold.add("voice_join");
  const p = vs.joinVoice("V1");
  await flush();
  await vs.setMuted(true);
  expect(calls.find((c) => c.cmd === "voice_join")!.args.audio.muted).toBe(false);
  release("voice_join", 1);
  await p;
  expect(calls.filter((c) => c.cmd === "voice_set_mic").map((c) => c.args)).toEqual([{ generation: 1, paused: true }]);
  expect(vs.mic.muted).toBe(true);
});

test("麦克风：加入期间切换后与加入时一致，不发送", async () => {
  hold.add("voice_join");
  const p = vs.joinVoice("V1");
  await flush();
  await vs.setMuted(true);
  await vs.setMuted(false);
  release("voice_join", 1);
  await p;
  expect(calls.some((c) => c.cmd === "voice_set_mic")).toBe(false);
});

test("麦克风：退出登录时释放语音并重置偏好", async () => {
  auto.voice_join = () => 1;
  await vs.setMuted(true);
  await vs.joinVoice("V1");
  ev(1, { type: "state", phase: "connected" });
  ev(1, { type: "mic", status: "active", muted: false, device: "d" });
  ev(1, { type: "mic_level", level: 50 });
  calls.length = 0;
  await logout();
  expect(calls.some((c) => c.cmd === "logout")).toBe(true);
  expect(vs.voice.phase).toBe("idle");
  expect(vs.mic).toMatchObject({ muted: false, status: "off", device: null, level: 0, message: null, busy: false });
});

test("麦克风：发言权限被收回后停止采集，恢复后重新开始", async () => {
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  ev(1, { type: "joined", me: peer("me"), peers: [] });
  ev(1, { type: "state", phase: "connected" });
  ev(1, { type: "mic", status: "active", muted: false, device: "d" });
  ev(1, { type: "peer_changed", patch: { id: "me", permissionSay: false } });
  ev(1, { type: "mic", status: "off", muted: false, message: "没有发言权限" });
  expect(vs.voice.me?.permissionSay).toBe(false);
  expect(vs.mic).toMatchObject({ status: "off", device: null, level: 0 });
  expect(vs.micText()).toBe("麦克风未开启");
  ev(1, { type: "peer_changed", patch: { id: "me", permissionSay: true } });
  ev(1, { type: "mic", status: "starting", muted: false });
  expect(vs.voice.me?.permissionSay).toBe(true);
  expect(vs.mic.status).toBe("starting");
});

test("麦克风：权限被拒绝时给出处理建议，取消静音即重试", async () => {
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  ev(1, { type: "state", phase: "connected" });
  ev(1, { type: "mic", status: "denied", muted: false, message: "权限被拒绝" });
  expect(vs.micFailed()).toBe(true);
  expect(vs.micText()).toBe("麦克风权限被拒绝");
  expect(vs.micHint()).toContain("系统设置");
  await vs.toggleMic();
  expect(calls.filter((c) => c.cmd === "voice_set_mic").map((c) => c.args.paused)).toEqual([false]);
  ev(1, { type: "mic", status: "active", muted: false, device: "d" });
  expect(vs.micFailed()).toBe(false);
  ev(1, { type: "mic", status: "no_device", muted: false, message: "没有可用的麦克风" });
  expect(vs.micHint()).toContain("连接麦克风");
});

test("麦克风：加入前静音随加入请求发送，重连与断开时清除设备状态", async () => {
  await vs.setMuted(true);
  expect(calls.some((c) => c.cmd === "voice_set_mic")).toBe(false);
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  expect(calls.find((c) => c.cmd === "voice_join")!.args.audio.muted).toBe(true);
  ev(1, { type: "mic", status: "active", muted: false, device: "d" });
  ev(1, { type: "state", phase: "reconnecting", message: "网络中断" });
  expect(vs.mic.status).toBe("off");
  ev(1, { type: "state", phase: "disconnected", reason: "replaced" });
  expect(vs.mic).toMatchObject({ status: "off", device: null, level: 0 });
  auto.voice_join = () => 2;
  await vs.joinVoice("V2");
  ev(1, { type: "mic", status: "active", muted: false, device: "old" });
  expect(vs.mic.device).toBeNull();
  vs.resetVoice();
  expect(vs.mic.muted).toBe(false);
});

test("麦克风：选择输入设备，失败时恢复之前的选择", async () => {
  auto.audio_inputs = () => ({ devices: [{ id: "coreaudio:a", name: "A", default: true }], selected: null });
  await vs.loadInputs();
  expect(vs.inputs.devices.length).toBe(1);
  await vs.selectInput("coreaudio:a");
  expect(calls.find((c) => c.cmd === "set_audio_input")!.args).toEqual({ id: "coreaudio:a" });
  expect(vs.inputs.selected).toBe("coreaudio:a");
  auto.set_audio_input = () => Promise.reject({ kind: "local", message: "x" });
  await vs.selectInput(null);
  expect(vs.inputs.selected).toBe("coreaudio:a");
  expect(vs.inputs.error).toBeTruthy();
});

test("耳机：未连接时关闭耳机同时静音，打开后恢复之前的状态", async () => {
  await vs.setDeafened(true);
  expect(vs.output.deafened).toBe(true);
  expect(vs.mic.muted).toBe(true);
  await vs.setDeafened(false);
  expect(vs.mic.muted).toBe(false);
  await vs.setMuted(true);
  await vs.setDeafened(true);
  await vs.setDeafened(false);
  expect(vs.mic.muted).toBe(true);
  await vs.setDeafened(true);
  await vs.setMuted(false);
  expect(vs.output.deafened).toBe(false);
  expect(calls.some((c) => c.cmd === "voice_set_deafen")).toBe(false);
});

test("耳机：离线先静音再关闭耳机，加入时带上关闭前的静音状态", async () => {
  await vs.setMuted(true);
  await vs.setDeafened(true);
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  expect(calls.find((c) => c.cmd === "voice_join")!.args.audio).toEqual({ muted: true, deafened: true, micBeforeDeaf: true });
});

test("耳机：未关闭时不发送关闭前的静音状态", async () => {
  await vs.setMuted(true);
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  expect(calls.find((c) => c.cmd === "voice_join")!.args.audio).toEqual({ muted: true, deafened: false, micBeforeDeaf: null });
});

test("耳机：关闭状态随加入请求发送，连接后可以切换", async () => {
  await vs.setDeafened(true);
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  expect(calls.find((c) => c.cmd === "voice_join")!.args).toMatchObject({ audio: { muted: true, deafened: true } });
  ev(1, { type: "state", phase: "connected" });
  ev(1, { type: "output", deafened: true, active: false });
  await vs.toggleDeafen();
  expect(calls.find((c) => c.cmd === "voice_set_deafen")!.args).toEqual({ generation: 1, deafened: false });
  ev(1, { type: "output", deafened: false, active: true, device: "内置扬声器" });
  ev(1, { type: "mic", status: "active", muted: false });
  expect(vs.output).toMatchObject({ deafened: false, active: true, device: "内置扬声器", busy: false });
  expect(vs.mic.muted).toBe(false);
  auto.voice_set_deafen = () => Promise.reject({ kind: "rejected", message: "服务端拒绝" });
  await vs.setDeafened(true);
  expect(vs.output.message).toBe("服务端拒绝");
  await vs.leaveVoice();
  expect(vs.output.active).toBe(false);
});

test("耳机：加入期间关闭，加入完成后发送一次", async () => {
  hold.add("voice_join");
  const j = vs.joinVoice("V1");
  await flush();
  await vs.setDeafened(true);
  release("voice_join", 1);
  await j;
  expect(calls.filter((c) => c.cmd === "voice_set_deafen").map((c) => c.args)).toEqual([{ generation: 1, deafened: true }]);
});

test("耳机：说话状态随成员离开、关闭耳机与旧代次事件更新", async () => {
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  ev(1, { type: "joined", me: peer("me"), peers: [peer("u1"), peer("u2")] });
  ev(1, { type: "state", phase: "connected" });
  ev(1, { type: "speaking", ids: ["u1", "u2"] });
  expect(vs.isSpeaking("u1") && vs.isSpeaking("u2")).toBe(true);
  ev(1, { type: "peer_left", id: "u2" });
  expect(vs.output.speaking).toEqual(["u1"]);
  ev(2, { type: "speaking", ids: ["u9"] });
  expect(vs.isSpeaking("u9")).toBe(false);
  ev(1, { type: "output", deafened: true, active: false });
  expect(vs.output.speaking).toEqual([]);
  ev(1, { type: "speaking", ids: ["u1"] });
  expect(vs.isSpeaking("u1")).toBe(false);
  ev(1, { type: "state", phase: "disconnected", reason: "lost" });
  expect(vs.output.active).toBe(false);
});

test("设备摘要：显示当前设备与设备提示", async () => {
  auto.voice_join = () => 1;
  await vs.leaveVoice();
  await vs.joinVoice("V1");
  ev(1, { type: "state", phase: "connected" });
  ev(1, { type: "mic", status: "active", muted: false, device: "内置麦克风" });
  ev(1, { type: "output", deafened: false, active: true, device: "内置扬声器" });
  expect(vs.deviceSummary()).toMatchObject({ text: "麦克风：内置麦克风 扬声器：内置扬声器", ok: true });
  ev(1, { type: "output", deafened: false, active: true, device: "耳机", message: "已改用系统默认设备" });
  expect(vs.deviceSummary().title).toContain("已改用系统默认设备");
  ev(1, { type: "mic", status: "denied", muted: false, message: "x" });
  ev(1, { type: "output", deafened: false, active: false, message: "扬声器已断开" });
  expect(vs.deviceSummary()).toMatchObject({ text: "麦克风：无权限 扬声器：未开启", ok: false });
});
