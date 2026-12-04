import { batch } from "solid-js";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { api, errorText, type Platform } from "../../lib/api";
import { Effect, applyEffectPrefs, playEffect } from "../effects";
import { channelById, channelPlatform, guildOfAny, guildPlatform, scopedPlatform } from "../session/state";
import { retryShareSdk } from "../sounds";
import { setDeafened, setMuted } from "./controls";
import { watchDenoiseFallback } from "./denoise";
import { watchDevices } from "./devices";
import { diag, ensureActivityTracking } from "./diag";
import { onVoiceEvent } from "./events";
import { stopMicTest } from "./micTest";
import { checkPtt, pttUp, sendTalk } from "./ptt";
import {
  IDLE, MIC_IDLE, OUT_IDLE, canRejoin, inputMode, mic, micTest, output, pttHeld,
  setAgoraFallback, setCanGoLive, setDenoiseModeState, setDenoiseState, setInputModeState, setInputs,
  setMic, setOutput, setOutputs, setVoice, voice, voiceActive, vt,
  type VoicePayload,
} from "./state";
import { clampVolume } from "./volumes";

let listening: Promise<UnlistenFn> | null = null;
function ensureListener() {
  listening ??= listen<VoicePayload>("voice://event", ({ payload }) => onVoiceEvent(payload)).catch((e) => {
    listening = null;
    throw e;
  });
  return listening;
}

export async function joinVoice(channelId: string, password: string | null = null, platformHint?: Platform) {
  if (voiceActive() && voice.channelId === channelId) return;
  ensureActivityTracking();
  const hit = channelById(channelId);
  const platform = hit ? guildPlatform(hit.guildId) : (guildOfAny(channelId) ? channelPlatform(channelId) : (platformHint ?? "kook"));
  const guildId = hit?.guildId ?? "";
  const p = scopedPlatform(platform);
  const my = ++vt.seq;
  const prevMicStatus = mic.status;
  const prevMicMuted = mic.muted;
  const prevDeafened = output.deafened;
  const vis = typeof document !== "undefined" ? document.visibilityState : "unknown";
  const hiddenMs = vt.hiddenAt !== null ? Math.max(0, Date.now() - vt.hiddenAt) : vt.lastHiddenMs;
  diag(
    "info",
    `voice join_start platform=${platform} channel=${channelId} req=${my} micMuted=${prevMicMuted} micStatus=${prevMicStatus} deafened=${prevDeafened} inputMode=${inputMode()} visibility=${vis}${hiddenMs !== null ? ` hiddenMs=${hiddenMs}` : ""}`,
  );
  const stoppedTest = micTest.on ? stopMicTest() : null;
  setCanGoLive(false);
  api.goliveAllowed(p).then((ok) => { if (my === vt.seq) setCanGoLive(ok); }, () => {});
  if (platform === "oopz") void retryShareSdk("oopz");
  setAgoraFallback(false);
  vt.joining = true;
  vt.wanted = null;
  vt.wantedDeaf = null;
  vt.early = [];
  vt.selfJoinPending = false;
  setVoice({ ...IDLE, channelId, platform, guildId, phase: "connecting" });
  setMic(MIC_IDLE);
  setOutput(OUT_IDLE);
  try {
    if (stoppedTest) {
      await stoppedTest;
      if (my !== vt.seq) return;
    }
    await Promise.all([ensureListener(), watchDenoiseFallback().catch(() => {})]);
    if (stoppedTest && my !== vt.seq) return;
    const sent = mic.muted;
    const sentDeaf = output.deafened;
    const ctx = p ? { platform: p, ...(guildId && platform === "oopz" ? { guildId } : {}) } : undefined;
    const generation = await api.voiceJoin(channelId, my, sent, sentDeaf, sentDeaf ? vt.micBeforeDeaf : null, password, ctx);
    if (my !== vt.seq) return;
    vt.joining = false;
    setVoice("generation", generation);
    const buffered = vt.early;
    vt.early = [];
    diag("info", `voice join_ok channel=${channelId} req=${my} gen=${generation} early=${buffered.length} wanted=${vt.wanted} wantedDeaf=${vt.wantedDeaf}`);
    for (const ev of buffered) onVoiceEvent(ev);
    const w = vt.wanted;
    const d = vt.wantedDeaf;
    vt.wanted = null;
    vt.wantedDeaf = null;
    if (d !== null && d !== sentDeaf) await setDeafened(d);
    if (w !== null && w !== sent) await setMuted(w);
  } catch (e) {
    if (my !== vt.seq) return;
    vt.joining = false;
    vt.early = [];
    diag("warn", `voice join_failed channel=${channelId} req=${my} error=${errorText(e)}`);
    setVoice({ phase: "disconnected", reason: "join_failed", message: errorText(e) });
  }
}

export async function leaveVoice() {
  pttUp();
  const my = ++vt.seq;
  vt.joining = false;
  vt.wanted = null;
  vt.wantedDeaf = null;
  vt.early = [];
  vt.selfJoinPending = false;
  batch(() => {
    setCanGoLive(false);
    setVoice({ ...IDLE });
    setMic(MIC_IDLE);
    setOutput(OUT_IDLE);
  });
  await api.voiceLeave(my).catch(() => {});
}

export async function disconnectVoice() {
  if (voiceActive()) playEffect(Effect.EXIT_CHANNEL);
  await leaveVoice();
}

export const setPasswordHandler = (f: (channelId: string) => void) => (vt.onPassword = f);

export async function revokeVoice() {
  const p = leaveVoice();
  setVoice({ channelId: "", phase: "disconnected", reason: "revoked", message: null });
  await p;
}

export function rejoinVoice() {
  if (canRejoin()) return joinVoice(voice.channelId);
}

export function voiceNetworkBack() {
  void checkPtt();
  if ((voice.phase === "reconnecting" || voice.phase === "connected") && voice.generation) api.voiceWake().catch(() => {});
}

export function dismissVoice() {
  if (voice.phase === "disconnected") setVoice({ ...IDLE });
}

export function resetVoice() {
  void stopMicTest();
  pttUp();
  vt.seq++;
  vt.joining = false;
  vt.wanted = null;
  vt.wantedDeaf = null;
  vt.early = [];
  vt.selfJoinPending = false;
  batch(() => {
    setCanGoLive(false);
    setAgoraFallback(false);
    setVoice({ ...IDLE });
    setMic({ muted: false, ...MIC_IDLE });
    setOutput({ deafened: false, ...OUT_IDLE, volumes: {}, shares: {}, shareBeforeMute: {}, denoised: {} });
  });
  vt.volumeOwner = "";
  for (const k of Object.keys(vt.beforeMute)) delete vt.beforeMute[k];
  vt.micBeforeDeaf = null;
  vt.lastHiddenMs = null;
}

export async function loadAudioPrefs() {
  void watchDenoiseFallback().catch(() => {});
  void watchDevices().catch(() => {});
  const my = [vt.masterSeq, vt.gainSeq, vt.inSeq, vt.outSeq, vt.denoiseSeq, vt.modeSeq];
  try {
    const p = await api.audioPrefs();
    if (!p) return;
    if (my[5] === vt.modeSeq) setInputModeState(p.pushToTalk === true ? "ptt" : "voice");
    if (!pttHeld()) sendTalk(false);
    if (my[0] === vt.masterSeq) { vt.masterOk = clampVolume(p.master); setOutput("master", vt.masterOk); }
    if (my[1] === vt.gainSeq) { vt.gainOk = clampVolume(p.gain); setOutput("gain", vt.gainOk); }
    if (my[2] === vt.inSeq) { vt.inOk = p.input; setInputs("selected", p.input); }
    if (my[3] === vt.outSeq) { vt.outOk = p.output; setOutputs("selected", p.output); }
    if (my[4] === vt.denoiseSeq) {
      setDenoiseState(Boolean(p.denoise));
      setDenoiseModeState(p.denoiseMode === "rnnoise" ? "rnnoise" : "agora");
    }
    if (typeof p.effectVolume === "number") applyEffectPrefs(p.effectVolume, p.effectsOff ?? []);
    if (!vt.switchesTouched && !voiceActive() && !vt.joining) {
      const deaf = Boolean(p.deafened);
      setOutput("deafened", deaf);
      setMic({ muted: deaf || Boolean(p.muted), status: deaf || p.muted ? "muted" : "off" });
      vt.micBeforeDeaf = deaf ? Boolean(p.muted) : null;
    }
    vt.switchesLoaded = true;
    diag(
      "info",
      `voice loadAudioPrefs muted=${Boolean(p.muted)} deafened=${Boolean(p.deafened)} pushToTalk=${p.pushToTalk === true} switchesTouched=${vt.switchesTouched} voiceActive=${voiceActive()} joining=${vt.joining}`,
    );
  } catch {
  }
}
