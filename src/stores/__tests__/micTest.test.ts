import { beforeEach, expect, mock, test } from "bun:test";

type Call = { on: boolean; request: number };
const calls: Call[] = [];
type MicEvent = { payload: { request: number; kind: "level" | "failed"; level?: number; message?: string } };
let onMicEvent: ((event: MicEvent) => void) | undefined;
let onDenoiseFallback: ((event: { payload: string }) => void) | undefined;
let listenImpl: () => Promise<() => void> = async () => () => {};
let invokeImpl = async (_args: Call): Promise<void> => {};
let failJoin = false;
let joins = 0;
mock.module("@tauri-apps/api/core", () => ({
  invoke: async (cmd: string, args: Call) => {
    if (cmd === "mic_test") {
      calls.push(args);
      await invokeImpl(args);
    }
    if (cmd === "voice_join") {
      joins++;
      if (failJoin) throw "加入失败";
    }
    return null;
  },
  Channel: class { onmessage = null; },
}));
mock.module("@tauri-apps/api/event", () => ({
  listen: (name: string, listener: (event: any) => void) => {
    if (name === "mic-test://event") onMicEvent = listener;
    if (name === "denoise://fallback") onDenoiseFallback = listener;
    return listenImpl();
  },
  emit: async () => {},
}));
const { startMicTest, stopMicTest, micTest, resetVoice, joinVoice, leaveVoice, voice, kookFallback, clearKookFallback, watchDenoiseFallback } = await import("../voice");

beforeEach(async () => {
  invokeImpl = async () => {};
  failJoin = false;
  joins = 0;
  listenImpl = async () => () => {};
  clearKookFallback();
  await stopMicTest();
  calls.length = 0;
});

test("监听迟到时停止测试不会再开启麦克风", async () => {
  let finish!: (f: () => void) => void;
  listenImpl = () => new Promise((r) => { finish = r; });
  const starting = startMicTest();
  await stopMicTest();
  finish(() => {});
  await starting;
  expect(micTest.on).toBe(false);
  expect(calls.map((x) => x.on)).toEqual([false]);
});

test("开始在途后停止携带较新的请求序号", async () => {
  let finish!: () => void;
  let started!: () => void;
  const inFlight = new Promise<void>((r) => { started = r; });
  invokeImpl = (args) => args.on ? new Promise((r) => { started(); finish = r; }) : Promise.resolve();
  const starting = startMicTest();
  await inFlight;
  await stopMicTest();
  finish();
  await starting;
  expect(calls.map((x) => x.on)).toEqual([true, false]);
  expect(calls[1]!.request).toBeGreaterThan(calls[0]!.request);
  expect(micTest.on).toBe(false);
});

test("账号复位会停止麦克风测试", async () => {
  await startMicTest();
  resetVoice();
  await Promise.resolve();
  expect(micTest.on).toBe(false);
  expect(calls.map((x) => x.on)).toEqual([true, false]);
});

test("旧测试迟到的音量和失败事件不影响新测试", async () => {
  await startMicTest();
  const previous = calls[calls.length - 1]!.request;
  await stopMicTest();
  await startMicTest();
  const current = calls[calls.length - 1]!.request;
  expect(current).toBeGreaterThan(previous);
  onMicEvent!({ payload: { request: previous, kind: "level", level: 99 } });
  onMicEvent!({ payload: { request: previous, kind: "failed", message: "旧设备已关闭" } });
  expect(micTest.on).toBe(true);
  expect(micTest.level).toBe(0);
  expect(micTest.error).toBeNull();
  onMicEvent!({ payload: { request: current, kind: "level", level: 37 } });
  expect(micTest.level).toBe(37);
  onMicEvent!({ payload: { request: current, kind: "failed", message: "当前设备已关闭" } });
  expect(micTest.on).toBe(false);
  expect(micTest.error).toBe("当前设备已关闭");
});

test("加入语音失败仍先停止麦克风测试", async () => {
  await startMicTest();
  failJoin = true;
  await joinVoice("failed-join");
  expect(calls.map((x) => x.on)).toEqual([true, false]);
  expect(micTest.on).toBe(false);
  expect(voice.phase).toBe("disconnected");
});

test("等待停止测试时取消加入不会发出迟到加入", async () => {
  await startMicTest();
  let stopped!: () => void;
  invokeImpl = (args) => args.on ? Promise.resolve() : new Promise((r) => { stopped = r; });
  const joining = joinVoice("cancelled-join");
  await leaveVoice();
  stopped();
  await joining;
  expect(joins).toBe(0);
  expect(micTest.on).toBe(false);
});

test("denoise://fallback 置位 kookFallback 且 clearKookFallback 清零", async () => {
  await watchDenoiseFallback();
  expect(kookFallback()).toBe(false);
  onDenoiseFallback!({ payload: "未登录 KOOK" });
  expect(kookFallback()).toBe(true);
  clearKookFallback();
  expect(kookFallback()).toBe(false);
});

test("startMicTest 重置 kookFallback 并在开启麦克风前注册 denoise://fallback", async () => {
  await watchDenoiseFallback();
  onDenoiseFallback!({ payload: "未登录 KOOK" });
  expect(kookFallback()).toBe(true);

  let fallbackRegisteredAtStart = false;
  invokeImpl = (args) => {
    if (args.on) fallbackRegisteredAtStart = typeof onDenoiseFallback === "function";
    return Promise.resolve();
  };

  const starting = startMicTest();
  expect(kookFallback()).toBe(false);
  await starting;
  expect(fallbackRegisteredAtStart).toBe(true);

  onDenoiseFallback!({ payload: "未登录 KOOK" });
  expect(kookFallback()).toBe(true);
  clearKookFallback();
  expect(kookFallback()).toBe(false);
});
