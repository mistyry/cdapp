import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  auto,
  calls,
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
const clientLogs = () => calls.filter((c) => c.cmd === "client_log").map((c) => c.args as { level: string; message: string });

test("voice 诊断日志记录加入、切换、事件、micFailed 告警与前后台时长，且不记录 mic_level 或密码", async () => {
  const originalDocument = Object.getOwnPropertyDescriptor(globalThis, "document");
  const originalWindow = Object.getOwnPropertyDescriptor(globalThis, "window");
  const realNow = Date.now;
  let now = 1_000_000;
  Date.now = () => now;

  try {
    const docListeners = new Map<string, Array<() => void>>();
    const winListeners = new Map<string, Array<() => void>>();
    const fakeDoc = {
      hidden: false,
      visibilityState: "visible",
      hasFocus: () => true,
      addEventListener: (type: string, cb: () => void) => {
        const list = docListeners.get(type) ?? [];
        list.push(cb);
        docListeners.set(type, list);
      },
    };
    const fakeWin = {
      addEventListener: (type: string, cb: () => void) => {
        const list = winListeners.get(type) ?? [];
        list.push(cb);
        winListeners.set(type, list);
      },
    };
    Object.defineProperty(globalThis, "document", { configurable: true, writable: true, value: fakeDoc });
    Object.defineProperty(globalThis, "window", { configurable: true, writable: true, value: fakeWin });

    calls.length = 0;
    auto.audio_prefs = () => ({ input: null, output: null, gain: 100, master: 100, effectVolume: 50, effectsOff: [], muted: false, deafened: false, pushToTalk: true });
    await vs.loadAudioPrefs();
    expect(clientLogs().some((l) => l.level === "info" && l.message.includes("loadAudioPrefs") && l.message.includes("pushToTalk=true"))).toBe(true);
    await vs.setInputMode("voice");

    calls.length = 0;
    auto.voice_join = () => 77;
    await vs.joinVoice("V1", "secret-pass");
    const joinLogs = clientLogs();
    expect(joinLogs.some((l) => l.level === "info" && l.message.includes("join_start") && l.message.includes("channel=V1"))).toBe(true);
    expect(joinLogs.some((l) => l.level === "info" && l.message.includes("join_ok") && l.message.includes("gen=77"))).toBe(true);
    expect(joinLogs.every((l) => !l.message.includes("secret-pass"))).toBe(true);

    calls.length = 0;
    ev(77, { type: "joined", me: peer("me", { micOff: false, permissionSay: true }), peers: [] });
    ev(77, { type: "state", phase: "connected" });
    ev(77, { type: "output", deafened: false, active: true, device: "扬声器" });
    ev(77, { type: "mic", status: "active", muted: false, device: "麦克风" });
    ev(77, { type: "mic_level", level: 65 });
    ev(77, { type: "mic_level", level: 82 });
    ev(77, { type: "peer_changed", patch: { id: "me", serverMute: true } });

    const activeLogs = clientLogs();
    expect(activeLogs.some((l) => l.message.includes("voice joined") && l.message.includes("permissionSay=true"))).toBe(true);
    expect(activeLogs.some((l) => l.message.includes("voice state") && l.message.includes("phase=connected"))).toBe(true);
    expect(activeLogs.some((l) => l.message.includes("voice output") && l.message.includes("false/false -> false/true"))).toBe(true);
    expect(activeLogs.some((l) => l.level === "info" && l.message.includes("voice mic") && l.message.includes("active/false"))).toBe(true);
    expect(activeLogs.some((l) => l.message.includes("self_peer_changed") && l.message.includes("serverMute"))).toBe(true);
    expect(activeLogs.some((l) => l.message.includes("mic_level"))).toBe(false);

    calls.length = 0;
    ev(77, { type: "mic", status: "denied", muted: false, message: "权限被拒绝" });
    expect(vs.micFailed()).toBe(true);
    expect(vs.micText()).toBe("麦克风权限被拒绝");
    expect(clientLogs().some((l) => l.level === "warn" && l.message.includes("denied/false"))).toBe(true);

    calls.length = 0;
    ev(77, { type: "mic", status: "muted", muted: true, message: "状态不一致" });
    expect(vs.micFailed()).toBe(false);
    expect(clientLogs().some((l) => l.level === "warn" && l.message.includes("denied/false -> muted/true"))).toBe(true);

    calls.length = 0;
    auto.voice_set_mic = () => Promise.reject({ kind: "rejected", message: "切麦失败" });
    await vs.setMuted(false);
    expect(clientLogs().some((l) => l.level === "info" && l.message.includes("setMuted muted=false"))).toBe(true);
    expect(clientLogs().some((l) => l.level === "warn" && l.message.includes("setMuted_err") && l.message.includes("切麦失败"))).toBe(true);

    calls.length = 0;
    auto.voice_set_deafen = () => Promise.reject({ kind: "rejected", message: "闭耳失败" });
    await vs.setDeafened(true);
    expect(clientLogs().some((l) => l.level === "info" && l.message.includes("setDeafened deafened=true"))).toBe(true);
    expect(clientLogs().some((l) => l.level === "warn" && l.message.includes("setDeafened_err") && l.message.includes("闭耳失败"))).toBe(true);

    calls.length = 0;
    fakeDoc.hidden = true;
    fakeDoc.visibilityState = "hidden";
    for (const cb of docListeners.get("visibilitychange") ?? []) cb();
    now += 35_000;
    fakeDoc.hidden = false;
    fakeDoc.visibilityState = "visible";
    for (const cb of docListeners.get("visibilitychange") ?? []) cb();
    for (const cb of winListeners.get("focus") ?? []) cb();
    const bgLogs = clientLogs();
    expect(bgLogs.some((l) => l.level === "info" && l.message.includes("voice visible") && l.message.includes("hiddenMs=35000") && l.message.includes("phase=connected"))).toBe(true);
    expect(bgLogs.some((l) => l.level === "info" && l.message.includes("voice focus") && l.message.includes("phase=connected"))).toBe(true);

    await vs.leaveVoice();
    calls.length = 0;
    fakeDoc.hidden = true;
    fakeDoc.visibilityState = "hidden";
    for (const cb of docListeners.get("visibilitychange") ?? []) cb();
    now += 5_000;
    fakeDoc.hidden = false;
    fakeDoc.visibilityState = "visible";
    for (const cb of docListeners.get("visibilitychange") ?? []) cb();
    for (const cb of winListeners.get("focus") ?? []) cb();
    expect(clientLogs()).toEqual([]);

    fakeDoc.hidden = true;
    fakeDoc.visibilityState = "hidden";
    for (const cb of docListeners.get("visibilitychange") ?? []) cb();
    now += 31_000;
    fakeDoc.hidden = false;
    fakeDoc.visibilityState = "visible";
    for (const cb of docListeners.get("visibilitychange") ?? []) cb();
    expect(clientLogs().some((l) => l.level === "info" && l.message.includes("hiddenMs=31000"))).toBe(true);
  } finally {
    Date.now = realNow;
    if (originalDocument) Object.defineProperty(globalThis, "document", originalDocument);
    else Reflect.deleteProperty(globalThis, "document");
    if (originalWindow) Object.defineProperty(globalThis, "window", originalWindow);
    else Reflect.deleteProperty(globalThis, "window");
    delete auto.voice_set_mic;
    delete auto.voice_set_deafen;
    await vs.leaveVoice();
  }
});

test("setMuted 在途时到达的瞬态 mic 事件记为 info 而非误报 warn", async () => {
  auto.voice_join = () => 88;
  await vs.joinVoice("V1");
  ev(88, { type: "state", phase: "connected" });
  ev(88, { type: "mic", status: "active", muted: false, device: "麦克风" });

  hold.add("voice_set_mic");
  const p = vs.setMuted(true);
  expect(vs.mic.busy).toBe(true);
  expect(vs.mic.muted).toBe(true);

  calls.length = 0;
  ev(88, { type: "mic", status: "active", muted: false, device: "麦克风" });
  const transientLogs = clientLogs();
  expect(transientLogs.some((l) => l.level === "info" && l.message.includes("voice mic") && l.message.includes("active/false"))).toBe(true);
  expect(transientLogs.some((l) => l.level === "warn")).toBe(false);

  release("voice_set_mic", null);
  await p;
  expect(vs.mic.busy).toBe(false);

  calls.length = 0;
  ev(88, { type: "mic", status: "muted", muted: true, device: "麦克风" });
  expect(clientLogs().some((l) => l.level === "warn" && l.message.includes("voice mic") && l.message.includes("active/false -> muted/true"))).toBe(true);

  await vs.leaveVoice();
});
