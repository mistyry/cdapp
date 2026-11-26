import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { api, errorText } from "../../lib/api";
import { watchDenoiseFallback } from "./denoise";
import { micTest, setAgoraFallback, setMicTest } from "./state";

let testListening: Promise<UnlistenFn> | null = null;
let testSeq = Date.now() * 1000;

export async function startMicTest() {
  const my = ++testSeq;
  setMicTest({ on: true, level: 0, error: null });
  setAgoraFallback(false);
  try {
    testListening ??= listen<{ request: number; kind: "level"; level: number } | { request: number; kind: "failed"; message: string }>("mic-test://event", (e) => {
      if (!micTest.on || e.payload.request !== testSeq) return;
      if (e.payload.kind === "level") setMicTest("level", e.payload.level);
      else setMicTest({ on: false, level: 0, error: e.payload.message });
    }).catch((e) => {
      testListening = null;
      throw e;
    });
    await testListening;
    if (my !== testSeq || !micTest.on) return;
    await watchDenoiseFallback().catch(() => {});
    if (my !== testSeq || !micTest.on) return;
    await api.micTest(true, my);
  } catch (e) {
    if (my === testSeq) setMicTest({ on: false, level: 0, error: errorText(e) });
  }
}

export async function stopMicTest() {
  const my = ++testSeq;
  setMicTest({ on: false, level: 0 });
  await api.micTest(false, my).catch(() => {});
}

export const toggleMicTest = () => (micTest.on ? stopMicTest() : startMicTest());
