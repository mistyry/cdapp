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

const { setSession, logout, onEvent } = await import("../session");
const vs = await import("../voice");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const ev = (generation: number, event: import("../voice").VoiceEvent, channelId = "V1") =>
  vs.onVoiceEvent({ generation, channelId, event });
const effectIds = () => calls.filter((c) => c.cmd === "effect_play").map((c) => c.args.id);

test("音量：成员音量限制在 0 至 200，退出登录时重置", async () => {
  await vs.setPeerVolume("u1", 250);
  expect(vs.volumeOf("u1")).toBe(200);
  expect(calls.find((c) => c.cmd === "voice_set_volume")!.args).toEqual({ userId: "u1", percent: 200 });
  await vs.setPeerVolume("u1", -5);
  expect(vs.volumeOf("u1")).toBe(0);
  expect(vs.volumeOf("u2")).toBe(100);
  await vs.setMasterVolume(80);
  expect(calls.find((c) => c.cmd === "voice_set_master")!.args).toEqual({ percent: 80 });
  vs.resetVoice();
  expect(vs.volumeOf("u1")).toBe(100);
  expect(vs.output.master).toBe(80);
  await vs.setMasterVolume(100);
});

test("音量：选择输出设备，失败时恢复之前的选择", async () => {
  auto.audio_outputs = () => ({ devices: [{ id: "coreaudio:s", name: "S", default: true }], selected: null });
  await vs.loadOutputs();
  expect(vs.outputs.devices.length).toBe(1);
  await vs.selectOutput("coreaudio:s");
  expect(calls.find((c) => c.cmd === "set_audio_output")!.args).toEqual({ id: "coreaudio:s" });
  auto.set_audio_output = () => Promise.reject({ kind: "local", message: "x" });
  await vs.selectOutput(null);
  expect(vs.outputs.selected).toBe("coreaudio:s");
});

test("音量：麦克风增益限制范围，连续调节以最新值为准，失败时恢复", async () => {
  await vs.setMicGain(100);
  auto.voice_set_gain = ({ percent }) => percent;
  await vs.setMicGain(250);
  expect(vs.output.gain).toBe(200);
  expect(calls[calls.length - 1].args).toEqual({ percent: 200 });
  hold.add("voice_set_gain");
  const a = vs.setMicGain(50);
  const b = vs.setMicGain(150);
  release("voice_set_gain", 150, (x) => x.percent === 150);
  await b;
  release("voice_set_gain", 50, (x) => x.percent === 50);
  await a;
  expect(vs.output.gain).toBe(150);
  hold.clear();
  auto.voice_set_gain = () => Promise.reject({ kind: "local", message: "x" });
  await vs.setMicGain(20);
  expect(vs.output.gain).toBe(150);
  expect(vs.mic.message).toContain("未生效");
  auto.voice_set_gain = ({ percent }) => percent;
  await vs.setMicGain(100);
});

test("音量：调节音量不改变静音与耳机状态", async () => {
  vs.resetVoice();
  await vs.setMuted(true);
  await vs.setDeafened(true);
  auto.voice_set_gain = ({ percent }) => percent;
  await vs.setMicGain(200);
  await vs.setMasterVolume(200);
  expect(vs.mic.muted).toBe(true);
  expect(vs.output.deafened).toBe(true);
  expect(calls.some((c) => c.cmd === "voice_set_mic" || c.cmd === "voice_set_deafen")).toBe(false);
  await vs.setMicGain(100);
  await vs.setMasterVolume(100);
  vs.resetVoice();
});

test("音量：较早请求成功、较新请求失败时恢复为较早的值", async () => {
  await vs.setMasterVolume(100);
  hold.add("voice_set_master");
  const a = vs.setMasterVolume(120);
  const b = vs.setMasterVolume(130);
  release("voice_set_master", null, (x) => x.percent === 120);
  await a;
  const i = pending.findIndex((x) => x.cmd === "voice_set_master");
  pending.splice(i, 1)[0].resolve(Promise.reject({ kind: "local", message: "x" }));
  await b;
  expect(vs.output.master).toBe(120);
  hold.clear();
  await vs.setMasterVolume(100);
});

test("总音量失败时恢复上次生效的值", async () => {
  await vs.setMasterVolume(60);
  auto.voice_set_master = () => Promise.reject({ kind: "local", message: "x" });
  await vs.setMasterVolume(90);
  expect(vs.output.master).toBe(60);
  expect(vs.output.message).toContain("未生效");
  delete auto.voice_set_master;
  await vs.setMasterVolume(100);
});

test("设备：读取保存的偏好，读取期间的选择不被覆盖", async () => {
  hold.add("audio_prefs");
  const p = vs.loadAudioPrefs();
  await flush();
  await vs.selectOutput("o2");
  release("audio_prefs", { input: "i1", output: "o1", gain: 130, master: 70 });
  await p;
  expect(vs.inputs.selected).toBe("i1");
  expect(vs.outputs.selected).toBe("o2");
  expect(vs.output.gain).toBe(130);
  expect(vs.output.master).toBe(70);
  hold.clear();
  await vs.setMicGain(100);
  await vs.setMasterVolume(100);
  await vs.selectInput(null);
  await vs.selectOutput(null);
});

test("设备：连续切换以最后一次为准，迟到的失败不回滚新选择", async () => {
  await vs.selectInput(null);
  hold.add("set_audio_input");
  const a = vs.selectInput("a");
  const b = vs.selectInput("b");
  release("set_audio_input", null, (x) => x.id === "b");
  await b;
  const i = pending.findIndex((x) => x.cmd === "set_audio_input");
  pending.splice(i, 1)[0].resolve(Promise.reject({ kind: "local", message: "x" }));
  await a;
  expect(vs.inputs.selected).toBe("b");
  expect(vs.inputs.error).toBeNull();
  hold.clear();
  await vs.selectInput(null);
});

test("设备：同名设备按序号区分，所选设备缺失时提示回退", async () => {
  auto.audio_outputs = () => ({
    devices: [{ id: "x1", name: "USB", default: false }, { id: "x2", name: "USB", default: true }, { id: "y", name: "内置", default: false }],
    selected: "gone",
  });
  await vs.loadOutputs();
  const opts = vs.deviceOptions(vs.outputs);
  expect(opts.map((o) => o.label)).toEqual(["USB 1", "USB 2", "内置"]);
  expect(opts[1].isDefault).toBe(true);
  expect(opts[1].title).toBe("USB 2");
  expect(vs.defaultName(vs.outputs)).toBe("USB");
  expect(vs.selectionMissing(vs.outputs)).toBe(true);
  await vs.selectOutput("y");
  expect(vs.selectionMissing(vs.outputs)).toBe(false);
  hold.add("audio_outputs");
  const l = vs.loadOutputs();
  await flush();
  await vs.selectOutput("x1");
  release("audio_outputs", { devices: [], selected: "y" });
  await l;
  expect(vs.outputs.selected).toBe("x1");
  hold.clear();
  await vs.selectOutput(null);
});

test("提示音：连接、成员进出与主动断开", async () => {
  const realNow = Date.now;
  let now = 1_000_000;
  Date.now = () => now;
  try {
    auto.voice_join = () => 1;
    await vs.joinVoice("V1");
    ev(1, { type: "state", phase: "connected" });
    expect(effectIds()).toEqual([]);
    ev(1, { type: "joined", me: peer("me"), peers: [] });
    expect(effectIds()).toEqual([1]);
    ev(1, { type: "peer_joined", peer: peer("u2") });
    expect(effectIds()).toEqual([1]);
    now += 1500;
    ev(1, { type: "peer_joined", peer: peer("u3") });
    ev(1, { type: "peer_joined", peer: peer("u3") });
    ev(1, { type: "peer_left", id: "u2" });
    ev(1, { type: "peer_left", id: "nobody" });
    expect(effectIds()).toEqual([1, 1, 2]);
    ev(1, { type: "state", phase: "reconnecting" });
    ev(1, { type: "state", phase: "connected" });
    expect(effectIds()).toEqual([1, 1, 2]);
    await vs.disconnectVoice();
    expect(effectIds()).toEqual([1, 1, 2, 3]);
  } finally {
    Date.now = realNow;
  }
});

test("提示音：电台频道离开不播放，人满时只播放进入装扮音效", async () => {
  const realNow = Date.now;
  let now = 3_000_000;
  Date.now = () => now;
  try {
    setSession("guilds", 0, { loaded: true, groups: [{ id: "g", name: "", channels: [{ id: "R1", name: "r", type: "unknown", radio: true }, { id: "V2", name: "v", type: "voice" }] }] });
    const crowd = Array.from({ length: 29 }, (_, k) => peer(`p${k}`));
    for (const ch of ["R1", "V2"]) {
      auto.voice_join = () => 1;
      await vs.joinVoice(ch);
      ev(1, { type: "joined", me: peer("me"), peers: crowd.slice(0, 27) });
      ev(1, { type: "state", phase: "connected" });
      now += 1500;
      calls.length = 0;
      ev(1, { type: "peer_left", id: "p0" });
      ev(1, { type: "peer_joined", peer: peer("p0") });
      ev(1, { type: "peer_joined", peer: peer("d1", { joinVoice: 10011 }) });
      ev(1, { type: "peer_joined", peer: peer("x1") });
      ev(1, { type: "peer_joined", peer: peer("d2", { joinVoice: 10012 }) });
      const items = calls.filter((c) => c.cmd === "effect_play_item").map((c) => c.args.item);
      if (ch === "R1") {
        expect(effectIds()).toEqual([1, 1]);
        expect(items).toEqual([10011, 10012]);
      } else {
        expect(effectIds()).toEqual([2, 1, 1]);
        expect(items).toEqual([10011]);
      }
      await vs.leaveVoice();
    }
  } finally {
    Date.now = realNow;
  }
});

test("提示音：开关麦与耳机", async () => {
  auto.voice_join = () => 1;
  await vs.joinVoice("V1");
  ev(1, { type: "state", phase: "connected" });
  calls.length = 0;
  await vs.setMuted(true);
  await vs.setMuted(false);
  await vs.setDeafened(true);
  await vs.setDeafened(false);
  expect(effectIds()).toEqual([4, 5, 8, 9]);
});

test("提示音：消息通知按会话与提及选择", async () => {
  setSession("me", { id: "me" } as any);
  const note = (extra: Record<string, unknown>) => onEvent({ type: "SYS_MSG", content: JSON.stringify({ type: "desktop_notification", body: { extra } }) });
  calls.length = 0;
  note({ msg_id: "m1", channel_id: "C9", author_id: 5 });
  note({ msg_id: "m1", channel_id: "C9", author_id: 5 });
  note({ msg_id: "m2", channel_id: "C9", author_id: 5, mention: true });
  note({ msg_id: "m3", chat_user_id: 5 });
  note({ msg_id: "m4", channel_id: "C9", author_id: "me" });
  note({ msg_id: "m5", channel_id: "C9", author_id: 5, gift_triggered: true });
  expect(effectIds()).toEqual([10, 13, 10]);
});

test("提示音：成员装扮音效", async () => {
  const realNow = Date.now;
  let now = 2_000_000;
  Date.now = () => now;
  try {
    auto.voice_join = () => 1;
    await vs.joinVoice("V1");
    ev(1, { type: "joined", me: peer("me", { joinVoice: 10148 }), peers: [] });
    ev(1, { type: "state", phase: "connected" });
    now += 1500;
    ev(1, { type: "peer_joined", peer: peer("u4", { joinVoice: 10011 }) });
    ev(1, { type: "peer_joined", peer: peer("u5") });
    const items = calls.filter((c) => c.cmd === "effect_play_item").map((c) => c.args.item);
    expect(items).toEqual([10148, 10011]);
    expect(effectIds()).toEqual([1]);
  } finally {
    Date.now = realNow;
  }
});
