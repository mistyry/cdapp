import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { api, errorText, type DenoiseMode } from "../../lib/api";
import { denoise, denoiseMode, setAgoraFallback, setDenoiseModeState, setDenoiseState, setMic, vt } from "./state";

let denoiseFallbackListening: Promise<UnlistenFn> | null = null;

export function watchDenoiseFallback() {
  denoiseFallbackListening ??= listen<string>("denoise://fallback", () => {
    setAgoraFallback(true);
  }).catch((e) => {
    denoiseFallbackListening = null;
    throw e;
  });
  return denoiseFallbackListening;
}

export async function applyDenoise(on: boolean, mode: DenoiseMode) {
  const my = ++vt.denoiseSeq;
  const prev = [denoise(), denoiseMode()] as const;
  setDenoiseState(on);
  setDenoiseModeState(mode);
  setAgoraFallback(false);
  try {
    await watchDenoiseFallback().catch(() => {});
    if (my !== vt.denoiseSeq) return;
    await api.voiceSetDenoise(on, mode);
  } catch (e) {
    if (my !== vt.denoiseSeq) return;
    setDenoiseState(prev[0]);
    setDenoiseModeState(prev[1]);
    setMic("message", `降噪未开启：${errorText(e)}`);
  }
}

export const setDenoise = (on: boolean) => applyDenoise(on, denoiseMode());
export const setDenoiseMode = (mode: DenoiseMode) => applyDenoise(denoise(), mode);
