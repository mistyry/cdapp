import { reconcile } from "solid-js/store";
import { readAccount, writeAccount } from "../../lib/accountState";
import { api, errorText } from "../../lib/api";
import { watchDenoiseFallback } from "./denoise";
import { SHARE_VOLUME_MAX, output, setAgoraFallback, setMic, setOutput, volumeOf, vt } from "./state";

export function parseVolumes(v: unknown): Record<string, number> {
  const out: Record<string, number> = {};
  if (!v || typeof v !== "object" || Array.isArray(v)) return out;
  for (const [id, n] of Object.entries(v)) {
    if (typeof n !== "number" || !Number.isFinite(n)) continue;
    const c = Math.max(0, Math.min(200, Math.round(n)));
    if (c !== 100) out[id] = c;
  }
  return out;
}

export function parseDenoised(v: unknown): string[] {
  return Array.isArray(v) ? [...new Set(v.filter((x): x is string => typeof x === "string" && x !== ""))] : [];
}

export async function loadPeerVolumes(me: string) {
  vt.volumeOwner = me;
  const [rawVol, rawDn, rawShare, rawShareMute] = await Promise.all([readAccount(me, "peerVolumes"), readAccount(me, "peerDenoise"), readAccount(me, "shareVolumes"), readAccount(me, "shareBeforeMute")]);
  if (vt.volumeOwner !== me) return;
  for (const [id, v] of Object.entries(parseVolumes(rawShare))) {
    if (!(id in output.shares)) setOutput("shares", id, v);
  }
  for (const [id, v] of Object.entries(parseVolumes(rawShareMute))) {
    if (v > 0 && !(id in output.shareBeforeMute)) setOutput("shareBeforeMute", id, v);
  }
  const stored = parseVolumes(rawVol);
  for (const id of parseDenoised(rawDn)) {
    if (id in output.denoised) continue;
    setOutput("denoised", id, true);
    void api.voiceSetPeerDenoise(id, true).catch(() => {});
  }
  for (const [id, v] of Object.entries(stored)) {
    if (id in output.volumes) continue;
    setOutput("volumes", id, v);
    await api.voiceSetVolume(id, v).catch(() => {});
  }
}

export async function togglePeerMute(id: string) {
  const v = volumeOf(id);
  if (v > 0) {
    vt.beforeMute[id] = v;
    await setPeerVolume(id, 0);
  } else {
    const back = vt.beforeMute[id] ?? 100;
    delete vt.beforeMute[id];
    await setPeerVolume(id, back);
  }
}

export const peerDenoised = (id: string) => output.denoised[id] === true;

export async function setPeerDenoise(id: string, on: boolean) {
  setOutput("denoised", id, on);
  if (vt.volumeOwner) writeAccount(vt.volumeOwner, "peerDenoise", Object.keys(output.denoised).filter((k) => output.denoised[k]));
  if (on) {
    setAgoraFallback(false);
    await watchDenoiseFallback().catch(() => {});
    if (output.denoised[id] !== true) return;
  }
  await api.voiceSetPeerDenoise(id, on).catch((e) => {
    setOutput("denoised", id, !on);
    setOutput({ message: errorText(e) });
  });
}

export async function setPeerVolume(id: string, percent: number) {
  const v = Math.max(0, Math.min(200, Math.round(percent)));
  setOutput("volumes", id, v);
  if (vt.volumeOwner) {
    const all = parseVolumes({ ...output.volumes });
    writeAccount(vt.volumeOwner, "peerVolumes", all);
  }
  await api.voiceSetVolume(id, v).catch((e) => setOutput({ message: errorText(e) }));
}

export const clampVolume = (percent: number) => Math.max(0, Math.min(200, Math.round(Number.isFinite(percent) ? percent : 100)));
export const clampShareVolume = (percent: number) => Math.min(SHARE_VOLUME_MAX, clampVolume(percent));
export const shareVolumeOf = (id: string) => clampShareVolume(output.shares[id] ?? 100);

export function storeShareVolume(id: string, percent: number) {
  const v = clampShareVolume(percent);
  setOutput("shares", id, v);
  if (vt.volumeOwner) writeAccount(vt.volumeOwner, "shareVolumes", parseVolumes({ ...output.shares }));
  return v;
}

export function shareMuteTarget(id: string) {
  const v = shareVolumeOf(id);
  const shares = { ...output.shareBeforeMute };
  let target: number;
  if (v > 0) {
    shares[id] = v;
    target = 0;
  } else {
    target = shares[id] ?? 100;
    delete shares[id];
  }
  setOutput("shareBeforeMute", reconcile(shares));
  if (vt.volumeOwner) writeAccount(vt.volumeOwner, "shareBeforeMute", parseVolumes(shares));
  return target;
}

export async function setMasterVolume(percent: number) {
  const v = clampVolume(percent);
  const my = ++vt.masterSeq;
  setOutput({ master: v, message: null });
  try {
    await api.voiceSetMaster(v);
    if (my > vt.masterOkSeq) { vt.masterOk = v; vt.masterOkSeq = my; }
  } catch (e) {
    if (my !== vt.masterSeq) return;
    setOutput({ master: vt.masterOk, message: `总音量未生效：${errorText(e)}` });
  }
}

export async function setMicGain(percent: number) {
  const v = clampVolume(percent);
  const my = ++vt.gainSeq;
  setOutput("gain", v);
  try {
    const applied = await api.voiceSetGain(v);
    if (my > vt.gainOkSeq) { vt.gainOk = typeof applied === "number" ? applied : v; vt.gainOkSeq = my; }
    if (my === vt.gainSeq) setOutput("gain", vt.gainOk);
  } catch (e) {
    if (my !== vt.gainSeq) return;
    setOutput("gain", vt.gainOk);
    setMic("message", `麦克风音量未生效：${errorText(e)}`);
  }
}
