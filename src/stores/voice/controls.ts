import { createEffect, createRoot } from "solid-js";
import { api, errorText } from "../../lib/api";
import { Effect, playEffect } from "../effects";
import { onHotkey, registerHotkeyTarget } from "../hotkey";
import { diag } from "./diag";
import { pttUp } from "./ptt";
import { PTT_ACTION, mic, micFailed, output, setMic, setOutput, voice, voiceActive, vt } from "./state";

export async function setMuted(muted: boolean) {
  vt.switchesTouched = true;
  if (muted) pttUp();
  const generation = voice.generation;
  const active = voiceActive();
  diag("info", `voice setMuted muted=${muted} active=${active} gen=${generation} joining=${vt.joining} prevMuted=${mic.muted} status=${mic.status}`);
  if (!active || !generation || vt.joining) {
    if (vt.joining) vt.wanted = muted;
    if (muted !== mic.muted) playEffect(muted ? Effect.MIC_MUTE : Effect.MIC_UNMUTE);
    setMic({ muted, status: muted ? "muted" : "off", message: null });
    if (!muted && output.deafened) setOutput("deafened", false);
    return;
  }
  setMic({ muted, busy: true, message: null, ...(muted ? { level: 0 } : {}) });
  try {
    await api.voiceSetMic(generation, muted);
    if (voice.generation === generation) playEffect(muted ? Effect.MIC_MUTE : Effect.MIC_UNMUTE);
  } catch (e) {
    diag("warn", `voice setMuted_err muted=${muted} gen=${generation} curGen=${voice.generation} error=${errorText(e)}`);
    if (voice.generation !== generation) return;
    setMic({ message: errorText(e) });
  } finally {
    if (voice.generation === generation) setMic("busy", false);
  }
}

export const toggleMic = () => setMuted(micFailed() ? false : !mic.muted);
onHotkey("mic.toggle", () => void toggleMic());
registerHotkeyTarget({ id: "mic.toggle", name: "开关麦克风", group: "语音" });

export async function setDeafened(deafened: boolean) {
  vt.switchesTouched = true;
  if (deafened) pttUp();
  const generation = voice.generation;
  const active = voiceActive();
  diag("info", `voice setDeafened deafened=${deafened} active=${active} gen=${generation} joining=${vt.joining} prevDeaf=${output.deafened} micMuted=${mic.muted}`);
  if (!active || !generation || vt.joining) {
    if (vt.joining) vt.wantedDeaf = deafened;
    if (deafened === output.deafened) return;
    playEffect(deafened ? Effect.DEAFEN : Effect.UNDEAFEN);
    if (deafened) {
      vt.micBeforeDeaf = mic.muted;
      setMic({ muted: true, status: "muted", message: null });
    } else {
      const before = vt.micBeforeDeaf ?? mic.muted;
      vt.micBeforeDeaf = null;
      setMic({ muted: before, status: before ? "muted" : "off", message: null });
    }
    setOutput({ deafened, speaking: [] });
    return;
  }
  setOutput({ deafened, busy: true, message: null, ...(deafened ? { speaking: [] } : {}) });
  try {
    await api.voiceSetDeafen(generation, deafened);
    if (voice.generation === generation) playEffect(deafened ? Effect.DEAFEN : Effect.UNDEAFEN);
  } catch (e) {
    diag("warn", `voice setDeafened_err deafened=${deafened} gen=${generation} curGen=${voice.generation} error=${errorText(e)}`);
    if (voice.generation !== generation) return;
    setOutput({ message: errorText(e) });
  } finally {
    if (voice.generation === generation) setOutput("busy", false);
  }
}

export const toggleDeafen = () => setDeafened(!output.deafened);
onHotkey("headset.toggle", () => void (!output.busy && toggleDeafen()));
registerHotkeyTarget({ id: "headset.toggle", name: "开关耳机", group: "语音" });
registerHotkeyTarget({ id: PTT_ACTION, name: "按键说话", group: "语音" });

createRoot(() => createEffect(() => {
  const muted = mic.muted;
  const deafened = output.deafened;
  const keepMuted = deafened ? (vt.micBeforeDeaf ?? muted) : muted;
  if (!vt.switchesLoaded) return;
  const key = `${keepMuted}:${deafened}`;
  if (key === vt.savedSwitches) return;
  vt.savedSwitches = key;
  void api.setVoiceSwitches(keepMuted, deafened).catch(() => {});
}));
