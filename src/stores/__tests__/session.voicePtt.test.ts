import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  auto,
  calls,
  flush,
  installSessionMocks,
  peer,
  resetKookSession,
} from "./helpers/sessionFixture";

installSessionMocks();

const { setSession, logout } = await import("../session");
const vs = await import("../voice");
const hk = await import("../hotkey");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const ev = (generation: number, event: import("../voice").VoiceEvent, channelId = "V1") =>
  vs.onVoiceEvent({ generation, channelId, event });
const effectIds = () => calls.filter((c) => c.cmd === "effect_play").map((c) => c.args.id);
const talks = () => calls.filter((c) => c.cmd === "voice_set_talk").map((c) => c.args.open);

async function pttRoom(bound = true) {
  auto.voice_join = () => 1;
  auto.voice_set_talk = ({ open }) => open;
  auto.hotkey_held = () => true;
  hk.applyHotkeyEntries(bound ? [{ action: "voice.ptt", keys: "F9", status: "registered" }] : []);
  await vs.setMuted(false);
  if (vs.output.deafened) await vs.setDeafened(false);
  await vs.setInputMode("ptt");
  await vs.joinVoice("V1");
  ev(1, { type: "state", phase: "connected" });
  ev(1, { type: "joined", me: peer("me"), peers: [] });
  ev(1, { type: "mic", status: "active", muted: false });
  calls.length = 0;
  return hk;
}

test("快捷键：开关耳机注册在语音分组并复用界面切换", async () => {
  const voiceGroup = hk.targetGroups().find((g) => g.group === "语音")!;
  expect(voiceGroup.targets.map((t) => [t.id, t.name])).toEqual([["mic.toggle", "开关麦克风"], ["headset.toggle", "开关耳机"], ["voice.ptt", "按键说话"]]);
  await vs.setMuted(false);
  hk.dispatchHotkey("headset.toggle");
  expect(vs.output.deafened).toBe(true);
  expect(vs.mic.muted).toBe(true);
  hk.dispatchHotkey("headset.toggle");
  expect(vs.output.deafened).toBe(false);
  expect(vs.mic.muted).toBe(false);
  hk.dispatchHotkey("mic.toggle");
  expect(vs.mic.muted).toBe(true);
  hk.dispatchHotkey("mic.toggle");
  expect(vs.mic.muted).toBe(false);
  expect(calls.some((c) => c.cmd === "voice_set_deafen")).toBe(false);
});

test("按键说话：模式切换写入后端并在读取时容忍缺字段", async () => {
  await vs.setInputMode("ptt");
  expect(vs.inputMode()).toBe("ptt");
  expect(calls.filter((c) => c.cmd === "voice_set_input_mode").map((c) => c.args.pushToTalk)).toEqual([true]);
  auto.audio_prefs = () => ({ input: null, output: null, gain: 100, master: 100, effectVolume: 30, effectsOff: [], muted: false, deafened: false });
  await vs.loadAudioPrefs();
  expect(vs.inputMode()).toBe("voice");
  auto.audio_prefs = () => ({ input: null, output: null, gain: 100, master: 100, effectVolume: 30, effectsOff: [], muted: false, deafened: false, pushToTalk: true });
  await vs.loadAudioPrefs();
  expect(vs.inputMode()).toBe("ptt");
  auto.voice_set_input_mode = () => { throw new Error("写入失败"); };
  await vs.setInputMode("voice");
  expect(vs.inputMode()).toBe("ptt");
  delete auto.voice_set_input_mode;
  await vs.setInputMode("voice");
  expect(vs.inputMode()).toBe("voice");
});

test("按键说话：按下开麦并播放开始音，松开关麦并播放结束音", async () => {
  await pttRoom();
  hk.dispatchHotkey({ action: "voice.ptt", down: true });
  hk.dispatchHotkey({ action: "voice.ptt", down: true });
  expect(vs.pttHeld()).toBe(true);
  expect(vs.isSpeaking("me")).toBe(false);
  ev(1, { type: "mic_level", level: 80 });
  expect(vs.isSpeaking("me")).toBe(true);
  hk.dispatchHotkey({ action: "voice.ptt", down: false });
  hk.dispatchHotkey({ action: "voice.ptt", down: false });
  expect(vs.pttHeld()).toBe(false);
  expect(vs.isSpeaking("me")).toBe(false);
  ev(1, { type: "mic_level", level: 80 });
  expect(vs.isSpeaking("me")).toBe(false);
  expect(talks()).toEqual([true, false]);
  expect(effectIds()).toEqual([7, 6]);
  await vs.setInputMode("voice");
  await vs.leaveVoice();
});

test("按键说话：语音感应模式与闭麦闭耳时按下无效且无音效", async () => {
  await pttRoom();
  await vs.setMuted(true);
  calls.length = 0;
  hk.dispatchHotkey({ action: "voice.ptt", down: true });
  hk.dispatchHotkey({ action: "voice.ptt", down: false });
  expect(vs.pttHeld()).toBe(false);
  expect(effectIds()).toEqual([]);
  await vs.setMuted(false);
  await vs.setDeafened(true);
  calls.length = 0;
  hk.dispatchHotkey({ action: "voice.ptt", down: true });
  hk.dispatchHotkey({ action: "voice.ptt", down: false });
  expect(vs.pttHeld()).toBe(false);
  expect(effectIds()).toEqual([]);
  await vs.setDeafened(false);
  await vs.setInputMode("voice");
  calls.length = 0;
  hk.dispatchHotkey({ action: "voice.ptt", down: true });
  expect(vs.pttHeld()).toBe(false);
  expect(talks()).toEqual([]);
  expect(effectIds()).toEqual([]);
  await vs.leaveVoice();
});

test("按键说话：按住时闭麦、断线、切模式、退出语音都会停止发送", async () => {
  await pttRoom();
  const press = () => hk.dispatchHotkey({ action: "voice.ptt", down: true });
  press();
  await vs.setMuted(true);
  expect(vs.pttHeld()).toBe(false);
  await vs.setMuted(false);
  ev(1, { type: "mic", status: "active", muted: false });
  press();
  ev(1, { type: "state", phase: "reconnecting" });
  expect(vs.pttHeld()).toBe(false);
  ev(1, { type: "state", phase: "connected" });
  press();
  await vs.setInputMode("voice");
  expect(vs.pttHeld()).toBe(false);
  await vs.setInputMode("ptt");
  press();
  await vs.leaveVoice();
  expect(vs.pttHeld()).toBe(false);
  expect(talks().filter((x) => !x).length).toBe(4);
  await vs.setInputMode("voice");
});

test("按键说话：核对后端发现已松开则停止，注销或录制时也停止", async () => {
  await pttRoom();
  hk.dispatchHotkey({ action: "voice.ptt", down: true });
  await vs.checkPtt();
  expect(vs.pttHeld()).toBe(true);
  auto.hotkey_held = () => false;
  await vs.checkPtt();
  expect(vs.pttHeld()).toBe(false);
  auto.hotkey_held = () => true;
  hk.dispatchHotkey({ action: "voice.ptt", down: true });
  hk.applyHotkeyEntries([{ action: "voice.ptt", keys: "F9", status: "failed", message: "x" }]);
  expect(vs.pttHeld()).toBe(false);
  hk.applyHotkeyEntries([{ action: "voice.ptt", keys: "F9", status: "registered" }]);
  hk.dispatchHotkey({ action: "voice.ptt", down: true });
  await hk.startRecording("mic.toggle");
  expect(vs.pttHeld()).toBe(false);
  hk.dispatchHotkey({ action: "voice.ptt", down: true });
  expect(vs.pttHeld()).toBe(false);
  await hk.stopRecording();
  await vs.setInputMode("voice");
  await vs.leaveVoice();
});

test("按键说话：未绑定时不发送且自身不显示说话", async () => {
  await pttRoom(false);
  expect(vs.pttBound()).toBe(false);
  expect(vs.pttHeld()).toBe(false);
  expect(talks()).toEqual([]);
  ev(1, { type: "mic_level", level: 80 });
  expect(vs.isSpeaking("me")).toBe(false);
  await vs.setInputMode("voice");
  ev(1, { type: "mic_level", level: 80 });
  expect(vs.isSpeaking("me")).toBe(true);
  await vs.leaveVoice();
});

test("按键说话：后端拒绝打开时撤销按住状态", async () => {
  await pttRoom();
  auto.voice_set_talk = () => false;
  hk.dispatchHotkey({ action: "voice.ptt", down: true });
  await flush();
  expect(vs.pttHeld()).toBe(false);
  await vs.setInputMode("voice");
  await vs.leaveVoice();
});
