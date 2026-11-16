import { beforeEach, expect, mock, test } from "bun:test";

const calls: { cmd: string; args: any }[] = [];
let reply: unknown = [];
let suspendGate: Promise<void> | null = null;
let suspendFails = false;
const handlers = new Map<string, (e: { payload: unknown }) => void>();
const live = new Map<string, number>();
let failListen: string | null = null;
mock.module("@tauri-apps/api/core", () => ({
  invoke: async (cmd: string, args: any) => {
    calls.push({ cmd, args });
    if (cmd === "hotkey_suspend" && args.on && suspendGate) await suspendGate;
    if (cmd === "hotkey_suspend" && args.on && suspendFails) throw new Error("挂起失败");
    return reply;
  },
  Channel: class {},
}));
mock.module("@tauri-apps/api/event", () => ({
  listen: async (name: string, cb: (e: { payload: unknown }) => void) => {
    if (name === failListen) throw new Error("listen 失败");
    handlers.set(name, cb);
    live.set(name, (live.get(name) ?? 0) + 1);
    return () => live.set(name, (live.get(name) ?? 1) - 1);
  },
}));

const hk = await import("../hotkey");

beforeEach(() => {
  calls.length = 0;
  reply = [];
  suspendGate = null;
  suspendFails = false;
  failListen = null;
});

test("监听部分失败时注销已注册项且重试后只有一份", async () => {
  failListen = "hotkey://trigger";
  await expect(hk.watchHotkeys()).rejects.toThrow("listen 失败");
  expect(live.get("hotkey://status")).toBe(0);
  failListen = null;
  await hk.watchHotkeys();
  await hk.watchHotkeys();
  expect(live.get("hotkey://status")).toBe(1);
  expect(live.get("hotkey://trigger")).toBe(1);
});

test("设置页刷新不调用 reload", async () => {
  await hk.refreshHotkeys();
  expect(calls.map((c) => c.cmd)).toEqual(["hotkey_list"]);
});

test("挂起失败后录制状态复位并补发解除", async () => {
  suspendFails = true;
  await hk.startRecording("mic.toggle");
  expect(hk.hotkeys.recording).toBeNull();
  expect(hk.hotkeys.error).toBeTruthy();
  const s = calls.filter((c) => c.cmd === "hotkey_suspend").map((c) => c.args);
  expect(s.map((a) => a.on)).toEqual([true, false]);
  expect(s[1].token).toBe(s[0].token);
  calls.length = 0;
  await hk.stopRecording();
  expect(calls.length).toBe(0);
});

test("带解绑注销时即使没有状态项也发出解绑", async () => {
  hk.registerHotkeyTarget({ id: "ghost.x", name: "残留", group: "其他" });
  expect(hk.hotkeys.entries["ghost.x"]).toBeUndefined();
  await hk.unregisterHotkeyTarget("ghost.x", { unbind: true });
  expect(calls.find((c) => c.cmd === "hotkey_bind")?.args).toEqual({ action: "ghost.x", keys: null });
});

const ev = (code: string, m: Partial<Record<"shiftKey" | "ctrlKey" | "altKey" | "metaKey", boolean>> = {}) =>
  ({ code, shiftKey: false, ctrlKey: false, altKey: false, metaKey: false, ...m });

test("组合键按约定顺序序列化", () => {
  expect(hk.comboOf(ev("KeyM", { ctrlKey: true, shiftKey: true }))).toBe("shift+control+KeyM");
  expect(hk.comboOf(ev("F5"))).toBe("F5");
  expect(hk.comboOf(ev("ControlLeft", { ctrlKey: true }))).toBeNull();
  expect(hk.comboOf(ev(""))).toBeNull();
  expect(hk.keysLabel("shift+control+KeyM", false)).toBe("Shift + Ctrl + M");
  expect(hk.keysLabel("alt+Digit1", false)).toBe("Alt + 1");
});

test("macOS 显示 Cmd 符号", () => {
  expect(hk.keysLabel("super+KeyK", true)).toBe("⌘ + K");
  expect(hk.keysLabel("super+KeyK", false)).toBe("Win + K");
  expect(hk.keysLabel("alt+KeyK", true)).toBe("Option + K");
});

test("拦截后端不支持的按键", () => {
  for (const code of ["IntlRo", "IntlYen", "Fn", "Unidentified", "F25", "AudioVolumeUp", "MediaPlay"]) {
    expect(hk.capture(ev(code, { ctrlKey: true }))).toEqual({ unsupported: true });
  }
  for (const code of ["KeyA", "Digit0", "Numpad5", "F24", "Space", "MediaPlayPause", "Backquote", "IntlBackslash", "ContextMenu"]) {
    expect(hk.capture(ev(code))).toEqual({ combo: code });
  }
  expect(hk.capture(ev("ShiftLeft", { shiftKey: true }))).toBeNull();
});

test("允许单键绑定", () => {
  expect(hk.capture(ev("KeyJ"))).toEqual({ combo: "KeyJ" });
});

const keyEvent = (code: string, m: Partial<Record<"shiftKey" | "ctrlKey" | "altKey" | "metaKey", boolean>> = {}) => {
  const e = { ...ev(code, m), prevented: 0, stopped: 0 } as any;
  e.preventDefault = () => e.prevented++;
  e.stopPropagation = () => e.stopped++;
  return e;
};

test("已绑定组合键在应用内被拦截，未绑定的不拦截，录制时不拦截", async () => {
  await hk.loadHotkeys();
  handlers.get("hotkey://status")!({
    payload: [
      { action: "headset.toggle", keys: "shift+alt+KeyP", status: "registered" },
      { action: "mic.toggle", keys: "Pause", status: "registered" },
      { action: "pad.x", keys: "KeyQ", status: "invalid" },
    ],
  });
  const bound = keyEvent("KeyP", { shiftKey: true, altKey: true });
  hk.guardBoundKeys(bound);
  expect([bound.prevented, bound.stopped]).toEqual([1, 1]);
  const pause = keyEvent("Pause");
  hk.guardBoundKeys(pause);
  expect(pause.prevented).toBe(1);
  for (const e of [keyEvent("KeyP", { shiftKey: true }), keyEvent("KeyP"), keyEvent("F12"), keyEvent("KeyI", { ctrlKey: true, shiftKey: true }), keyEvent("KeyQ"), keyEvent("AltLeft", { altKey: true })]) {
    hk.guardBoundKeys(e);
    expect([e.code, e.prevented, e.stopped]).toEqual([e.code, 0, 0]);
  }
  await hk.startRecording("mic.toggle");
  const rec = keyEvent("KeyP", { shiftKey: true, altKey: true });
  hk.guardBoundKeys(rec);
  expect(rec.prevented).toBe(0);
  await hk.stopRecording();
  const added: string[] = [];
  const removed: string[] = [];
  const off = hk.installHotkeyGuard({
    addEventListener: (t: string, _f: unknown, c: unknown) => added.push(`${t}:${c}`),
    removeEventListener: (t: string, _f: unknown, c: unknown) => removed.push(`${t}:${c}`),
  } as any);
  off();
  expect(added).toEqual(["keydown:true", "keyup:true"]);
  expect(removed).toEqual(added);
});

test("按动作 ID 分发并支持前缀", () => {
  const hits: string[] = [];
  hk.onHotkey("test.exact", (a) => hits.push(`e:${a}`));
  hk.onHotkey("pad.", (a) => hits.push(`p:${a}`));
  hk.onHotkey("pad.special.", (a) => hits.push(`s:${a}`));
  hk.dispatchHotkey("test.exact");
  hk.dispatchHotkey("pad.1.play");
  hk.dispatchHotkey("pad.special.x");
  hk.dispatchHotkey("unknown");
  expect(hits).toEqual(["e:test.exact", "p:pad.1.play", "s:pad.special.x"]);
});

test("单次动作只在按下时触发，按住动作收到按下与松开", () => {
  const hits: string[] = [];
  hk.onHotkey("tap.a", (a) => hits.push(`tap:${a}`));
  hk.onHotkeyHold("hold.a", (a, down) => hits.push(`${down ? "down" : "up"}:${a}`));
  hk.dispatchHotkey({ action: "tap.a", down: true });
  hk.dispatchHotkey({ action: "tap.a", down: false });
  hk.dispatchHotkey({ action: "hold.a", down: true });
  hk.dispatchHotkey({ action: "hold.a", down: false });
  hk.dispatchHotkey("hold.a");
  expect(hits).toEqual(["tap:tap.a", "down:hold.a", "up:hold.a", "down:hold.a"]);
});

test("录制时屏蔽按下但放行松开，开始录制先释放按住项", async () => {
  const hits: string[] = [];
  let resets = 0;
  hk.onHotkeyHold("hold.rec", (_, down) => hits.push(down ? "down" : "up"));
  hk.onHotkeyReset(() => resets++);
  await hk.startRecording("mic.toggle");
  expect(resets).toBe(1);
  hk.dispatchHotkey({ action: "hold.rec", down: true });
  hk.dispatchHotkey({ action: "hold.rec", down: false });
  expect(hits).toEqual(["up"]);
  await hk.stopRecording();
});

test("目标表注册注销与冲突名称", async () => {
  await hk.loadHotkeys();
  calls.length = 0;
  hk.registerHotkeyTarget({ id: "pad.a.play", name: "播放 A", group: "音效板" });
  hk.registerHotkeyTarget({ id: "pad.b.play", name: "播放 B", group: "音效板" });
  hk.registerHotkeyTarget({ id: "pad.a.play", name: "播放 甲", group: "音效板" });
  const pad = hk.targetGroups().find((g) => g.group === "音效板")!;
  expect(pad.targets.map((t) => t.name)).toEqual(["播放 甲", "播放 B"]);
  expect(hk.statusText({ action: "pad.b.play", keys: "F1", status: "duplicate", with: "pad.a.play" })).toBe("与播放 甲冲突");

  handlers.get("hotkey://status")!({ payload: [{ action: "pad.b.play", keys: "F2", status: "registered" }] });
  await hk.unregisterHotkeyTarget("pad.a.play");
  expect(calls.some((c) => c.cmd === "hotkey_bind")).toBe(false);
  expect(hk.targetName("pad.a.play")).toBe("pad.a.play");

  await hk.unregisterHotkeyTarget("pad.b.play", { unbind: true });
  expect(calls.find((c) => c.cmd === "hotkey_bind")?.args).toEqual({ action: "pad.b.play", keys: null });
  expect(hk.targetGroups().some((g) => g.group === "音效板")).toBe(false);
});

test("加载时先强制复位再读取", async () => {
  await hk.loadHotkeys();
  expect(calls.map((c) => c.cmd)).toEqual(["hotkey_reload", "hotkey_list"]);
});

test("事件更新状态并在录制时不分发", async () => {
  await hk.loadHotkeys();
  const hits: string[] = [];
  hk.onHotkey("rec.a", (a) => hits.push(a));
  handlers.get("hotkey://status")!({ payload: [{ action: "mic.toggle", keys: "F1", status: "failed", message: "x" }] });
  expect(hk.hotkeys.entries["mic.toggle"]?.status).toBe("failed");
  expect(hk.statusText(hk.hotkeys.entries["mic.toggle"])).toBe("快捷键监听不可用");
  await hk.startRecording("mic.toggle");
  handlers.get("hotkey://trigger")!({ payload: "rec.a" });
  expect(hits).toEqual([]);
  await hk.stopRecording();
  handlers.get("hotkey://trigger")!({ payload: "rec.a" });
  expect(hits).toEqual(["rec.a"]);
  const s = calls.filter((c) => c.cmd === "hotkey_suspend").map((c) => c.args);
  expect(s.map((a) => a.on)).toEqual([true, false]);
  expect(s[0].token).toBe(s[1].token);
});

test("解除挂起先等待挂起请求并带上同一代号", async () => {
  let open!: () => void;
  suspendGate = new Promise((r) => (open = r));
  void hk.startRecording("mic.toggle");
  const stop = hk.stopRecording();
  await Promise.resolve();
  expect(calls.filter((c) => c.cmd === "hotkey_suspend").length).toBe(1);
  open();
  await stop;
  const s = calls.filter((c) => c.cmd === "hotkey_suspend").map((c) => c.args);
  expect(s.map((a) => a.on)).toEqual([true, false]);
  expect(s[1].token).toBe(s[0].token);
});

test("绑定结束录制并应用返回的状态", async () => {
  await hk.startRecording("mic.toggle");
  reply = [{ action: "mic.toggle", keys: "control+KeyM", status: "registered" }];
  await hk.bindHotkey("mic.toggle", "control+KeyM");
  expect(hk.hotkeys.recording).toBeNull();
  expect(hk.hotkeys.entries["mic.toggle"]?.keys).toBe("control+KeyM");
  const order = calls.map((c) => c.cmd);
  expect(order.lastIndexOf("hotkey_suspend")).toBeLessThan(order.indexOf("hotkey_bind"));
  reply = [];
  await hk.bindHotkey("mic.toggle", null);
  expect(hk.hotkeys.entries["mic.toggle"]).toBeUndefined();
});
