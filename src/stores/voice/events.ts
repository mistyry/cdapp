import { batch } from "solid-js";
import { produce } from "solid-js/store";
import { Effect, playEffect, playJoin } from "../effects";
import { channelById } from "../session/state";
import { diag } from "./diag";
import { pttUp } from "./ptt";
import { IDLE, MIC_IDLE, MIC_WARN_STATUSES, OUT_IDLE, clearSelfSpeaking, mic, onSelfLevel, output, setMic, setOutput, setVoice, voice, vt, type VoicePayload } from "./state";

const PEER_QUIET_MS = 1000;
const PEER_LIMIT = 30;
const peerSoundOk = () => voice.phase === "connected" && Date.now() >= vt.quietUntil;
const inRadio = () => Boolean(channelById(voice.channelId)?.channel.radio);

export function onVoiceEvent(p: VoicePayload) {
  if (vt.joining) {
    if (p.channelId === voice.channelId) vt.early.push(p);
    return;
  }
  if (!voice.generation || p.generation !== voice.generation) return;
  const ev = p.event;
  switch (ev.type) {
    case "state":
      diag(
        ev.phase === "disconnected" && ev.reason && ev.reason !== "left" ? "warn" : "info",
        `voice state gen=${p.generation} channel=${p.channelId} phase=${ev.phase}${ev.reason ? ` reason=${ev.reason}` : ""}${ev.attempt !== undefined ? ` attempt=${ev.attempt}/${ev.max ?? "?"}` : ""}${ev.message ? ` msg=${ev.message}` : ""}`,
      );
      if (ev.phase !== "connected") pttUp();
      if (ev.phase === "disconnected") {
        batch(() => {
          setMic(MIC_IDLE);
          setOutput(OUT_IDLE);
          clearSelfSpeaking();
          if (ev.reason === "left") {
            setVoice({ ...IDLE });
            return;
          }
          if (ev.reason === "password") vt.onPassword(p.channelId);
          setVoice({ phase: "disconnected", reason: ev.reason ?? "lost", message: ev.message ?? null, peers: [], attempt: 0, retryAt: null, quality: null, rtt: null });
        });
        return;
      }
      if (ev.phase === "reconnecting") {
        setMic({ status: "off", level: 0 });
        setOutput({ active: false, speaking: [] });
        clearSelfSpeaking();
        setVoice({
          phase: "reconnecting", reason: null, message: ev.message ?? null, quality: null, rtt: null,
          attempt: ev.attempt ?? voice.attempt + 1, maxAttempts: ev.max ?? voice.maxAttempts,
          retryAt: ev.retry_in_ms !== undefined ? Date.now() + ev.retry_in_ms : null,
        });
        return;
      }
      if (ev.phase === "connected" && voice.phase === "connecting") {
        vt.quietUntil = Date.now() + PEER_QUIET_MS;
        vt.selfJoinPending = true;
        if (voice.me) { vt.selfJoinPending = false; playJoin(voice.me.joinVoice); }
      } else if (ev.phase === "connected") {
        vt.quietUntil = Date.now() + PEER_QUIET_MS;
      }
      setVoice({ phase: ev.phase, reason: null, message: null, retryAt: null, ...(ev.phase === "connected" ? { attempt: 0 } : {}) });
      return;
    case "link":
      setVoice({ quality: ev.quality ?? null, rtt: ev.rtt ?? null });
      return;
    case "joined":
      diag(
        "info",
        `voice joined gen=${p.generation} channel=${p.channelId} peers=${ev.peers.length} meMicOff=${ev.me.micOff} serverMute=${ev.me.serverMute} permissionSay=${ev.me.permissionSay} localMuted=${mic.muted} localMicStatus=${mic.status}`,
      );
      setVoice({ me: ev.me, peers: ev.peers.filter((x) => x.id !== ev.me.id) });
      if (vt.selfJoinPending) { vt.selfJoinPending = false; playJoin(ev.me.joinVoice); }
      return;
    case "peer_joined":
      if (ev.peer.id === voice.me?.id) return;
      if (peerSoundOk() && !voice.peers.some((x) => x.id === ev.peer.id)) {
        const crowded = voice.peers.length + 2 > PEER_LIMIT;
        if (!crowded || (inRadio() && ev.peer.joinVoice)) playJoin(ev.peer.joinVoice);
      }
      setVoice("peers", (list) => [...list.filter((x) => x.id !== ev.peer.id), ev.peer]);
      return;
    case "peer_left":
      if (peerSoundOk() && voice.peers.some((x) => x.id === ev.id) && voice.peers.length + 1 < PEER_LIMIT && !inRadio()) playEffect(Effect.USER_LEAVE);
      setVoice("peers", (list) => list.filter((x) => x.id !== ev.id));
      setOutput("speaking", (s) => s.filter((x) => x !== ev.id));
      return;
    case "output":
      diag(
        ev.message ? "warn" : "info",
        `voice output gen=${p.generation} ${output.deafened}/${output.active} -> ${ev.deafened}/${ev.active}${ev.device ? ` dev=${ev.device}` : ""}${ev.message ? ` msg=${ev.message}` : ""}`,
      );
      if (ev.deafened) pttUp();
      setOutput({ deafened: ev.deafened, active: ev.active, device: ev.device ?? null, message: ev.message ?? null, ...(ev.deafened ? { speaking: [] } : {}) });
      return;
    case "speaking":
      setOutput("speaking", output.deafened ? [] : ev.ids);
      return;
    case "mic": {
      const mismatch = (ev.status === "active" && ev.muted)
        || (ev.status === "muted" && !ev.muted)
        || (!mic.busy && !output.busy && ev.muted !== mic.muted);
      const level = MIC_WARN_STATUSES.includes(ev.status) || mismatch ? "warn" : "info";
      diag(
        level,
        `voice mic gen=${p.generation} ${mic.status}/${mic.muted} -> ${ev.status}/${ev.muted}${ev.device ? ` dev=${ev.device}` : ""}${ev.message ? ` msg=${ev.message}` : ""}`,
      );
      if (ev.muted || ev.status !== "active") pttUp();
      if (ev.status !== "active" || ev.muted) clearSelfSpeaking();
      setMic({ status: ev.status, muted: ev.muted, device: ev.device ?? null, message: ev.message ?? null, ...(ev.status === "active" ? {} : { level: 0 }) });
      return;
    }
    case "mic_level":
      if (mic.status === "active") { setMic("level", ev.level); onSelfLevel(ev.level); }
      return;
    case "peer_changed": {
      const { id, ...rest } = ev.patch;
      const patch = Object.fromEntries(Object.entries(rest).filter(([, v]) => v !== undefined));
      if (voice.me?.id === id) {
        diag("info", `voice self_peer_changed gen=${p.generation} patch=${JSON.stringify(patch)}`);
      }
      setVoice(produce((s) => {
        if (s.me?.id === id) Object.assign(s.me, patch);
        const peer = s.peers.find((x) => x.id === id);
        if (peer) Object.assign(peer, patch);
      }));
      return;
    }
  }
}
