import { api } from "../../lib/api";
import { mic, voice, voiceActive, vt } from "./state";

export const diag = (level: "info" | "warn" | "debug", message: string) => void api.clientLog(level, message).catch(() => {});

const IDLE_LOG_MS = 30_000;
const trackedDocs = new WeakSet<object>();
const trackedWins = new WeakSet<object>();

function onVisibilityChange() {
  if (typeof document === "undefined") return;
  if (document.hidden) {
    vt.hiddenAt = Date.now();
    return;
  }
  const hiddenMs = vt.hiddenAt !== null ? Math.max(0, Date.now() - vt.hiddenAt) : null;
  vt.hiddenAt = null;
  if (hiddenMs !== null) vt.lastHiddenMs = hiddenMs;
  if (voiceActive() || (hiddenMs !== null && hiddenMs >= IDLE_LOG_MS)) {
    diag("info", `voice visible hiddenMs=${hiddenMs ?? 0} phase=${voice.phase} micStatus=${mic.status} micMuted=${mic.muted}`);
  }
}

function onWindowFocus() {
  if (!voiceActive()) return;
  const vis = typeof document !== "undefined" ? document.visibilityState : "unknown";
  diag("info", `voice focus phase=${voice.phase} micStatus=${mic.status} micMuted=${mic.muted} visibility=${vis}`);
}

export function ensureActivityTracking() {
  if (typeof document !== "undefined" && typeof document.addEventListener === "function" && !trackedDocs.has(document)) {
    trackedDocs.add(document);
    if (document.hidden && vt.hiddenAt === null) vt.hiddenAt = Date.now();
    document.addEventListener("visibilitychange", onVisibilityChange);
  }
  if (typeof window !== "undefined" && typeof window.addEventListener === "function" && !trackedWins.has(window)) {
    trackedWins.add(window);
    window.addEventListener("focus", onWindowFocus);
  }
}

ensureActivityTracking();
