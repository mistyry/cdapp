import { api, errorText } from "../../lib/api";
import { Effect, playEffect } from "../effects";
import { hotkeys, onHotkeyHold, onHotkeyReset, onHotkeyStatus } from "../hotkey";
import { diag } from "./diag";
import { PTT_ACTION, clearSelfSpeaking, inputMode, mic, output, pttHeld, setInputModeState, setMic, setPttHeld, voice, voiceActive, vt, type InputMode } from "./state";

export function sendTalk(open: boolean) {
  const my = ++vt.talkSeq;
  void api.voiceSetTalk(open).then(
    (applied) => { if (my === vt.talkSeq && !applied && pttHeld()) setPttHeld(false); },
    () => {},
  );
}

export const pttBound = () => {
  const e = hotkeys.entries[PTT_ACTION];
  return !!e && (e.status === "registered" || e.status === "suspended");
};

const PTT_CHECK_MS = 1000;
let pttTimer: ReturnType<typeof setInterval> | undefined;

export async function checkPtt() {
  if (!pttHeld()) return;
  const held = await api.hotkeyHeld(PTT_ACTION).catch(() => false);
  if (!held) pttUp();
}

export function pttDown() {
  const skip = inputMode() !== "ptt" ? "非按键说话模式" : pttHeld() ? null
    : voice.phase !== "connected" || !voice.generation ? `语音${voice.phase}`
    : mic.muted ? "麦克风已关" : output.deafened ? "耳机已关" : null;
  if (skip) diag("info", `按键说话按下被忽略：${skip}`);
  if (inputMode() !== "ptt" || pttHeld()) return;
  if (voice.phase !== "connected" || !voice.generation) return;
  if (mic.muted || output.deafened) return;
  setPttHeld(true);
  playEffect(Effect.PTT_START);
  sendTalk(true);
  clearInterval(pttTimer);
  pttTimer = setInterval(() => void checkPtt(), PTT_CHECK_MS);
}

export function pttUp() {
  clearInterval(pttTimer);
  pttTimer = undefined;
  if (!pttHeld()) return;
  setPttHeld(false);
  clearSelfSpeaking();
  setMic("level", 0);
  sendTalk(false);
  if (voiceActive()) playEffect(Effect.PTT_END);
}

export async function setInputMode(mode: InputMode) {
  if (mode === inputMode()) return;
  pttUp();
  const my = ++vt.modeSeq;
  const prev = inputMode();
  setInputModeState(mode);
  clearSelfSpeaking();
  try {
    await api.voiceSetInputMode(mode === "ptt");
  } catch (e) {
    if (my !== vt.modeSeq) return;
    setInputModeState(prev);
    setMic("message", errorText(e));
  }
}

onHotkeyHold(PTT_ACTION, (_, down) => (down ? pttDown() : pttUp()));
onHotkeyReset(pttUp);
onHotkeyStatus(() => {
  if (hotkeys.entries[PTT_ACTION]?.status !== "registered") pttUp();
});
