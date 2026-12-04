import { createStore } from "solid-js/store";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { api, errorText, type Platform, type ShareEvent, type ShareSource, type ShareViewer } from "../lib/api";
import { readAccount, writeAccount } from "../lib/accountState";
import { report } from "./session/state";
import { voice, voicePlatform } from "./voice";

export type AudioTab = "screen" | "window";
const AUDIO_OFF: Record<AudioTab, boolean> = { screen: false, window: false };
export const [shareAudio, setShareAudioState] = createStore<Record<AudioTab, boolean>>({ ...AUDIO_OFF });
let audioOwner = "";

export function parseShareAudio(v: unknown): Record<AudioTab, boolean> {
  const o = v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : {};
  return { screen: o.screen === true, window: o.window === true };
}

export async function loadShareAudio(me: string) {
  audioOwner = me;
  const raw = await readAccount(me, "shareAudio");
  if (audioOwner === me) setShareAudioState(parseShareAudio(raw));
}

export function resetShareAudio() {
  audioOwner = "";
  setShareAudioState({ ...AUDIO_OFF });
}

export function setShareAudio(tab: AudioTab, on: boolean) {
  setShareAudioState(tab, on);
  if (audioOwner) writeAccount(audioOwner, "shareAudio", { ...shareAudio });
}

type Phase = "idle" | "starting" | "live";
type State = {
  phase: Phase;
  generation: number;
  channelId: string;
  source: ShareSource | null;
  resolution: number;
  frameRate: number;
  audio: boolean;
  width: number;
  height: number;
  kbps: number;
  fps: number;
  updating: boolean;
  watchable: boolean;
  viewers: ShareViewer[];
  viewerLimit: number;
  error: string | null;
};

const IDLE: State = {
  phase: "idle", generation: 0, channelId: "", source: null,
  resolution: 1080, frameRate: 60, audio: false,
  width: 0, height: 0, kbps: 0, fps: 0, updating: false, watchable: false, viewers: [], viewerLimit: 0, error: null,
};

export const [share, setShare] = createStore<State>({ ...IDLE, viewers: [] });
export const sharing = () => share.phase !== "idle";
export const clearShareError = () => setShare("error", null);

export const RESOLUTIONS = [{ v: 360, name: "360p" }, { v: 720, name: "720p" }, { v: 1080, name: "1080p" }];
export const FRAME_RATES = [{ v: 15, name: "15 帧" }, { v: 30, name: "30 帧" }, { v: 60, name: "60 帧" }];
export const resolutionsFor = (p: Platform) => (p === "oopz" ? RESOLUTIONS : RESOLUTIONS.filter((r) => r.v >= 720));
export const frameRatesFor = (p: Platform) => (p === "oopz" ? FRAME_RATES : FRAME_RATES.filter((f) => f.v >= 30));
export const defaultTierFor = (p: Platform) => (p === "oopz" ? { resolution: 360, frameRate: 15 } : { resolution: 1080, frameRate: 60 });

type Payload = { generation: number; event: ShareEvent };

let early: Payload[] = [];
let listening: Promise<UnlistenFn> | null = null;
function ensureListener() {
  listening ??= listen<Payload>("share://event", ({ payload }) => onShareEvent(payload)).catch((e) => {
    listening = null;
    throw e;
  });
  return listening;
}

export function onShareEvent(p: Payload) {
  if (share.phase === "starting" && share.generation === 0) {
    early.push(p);
    return;
  }
  if (p.generation !== share.generation) return;
  const e = p.event;
  switch (e.kind) {
    case "live":
      setShare({ phase: "live", width: e.width, height: e.height, watchable: e.watchable });
      break;
    case "tier":
      setShare({ resolution: e.resolution, frameRate: e.frameRate, width: e.width, height: e.height });
      break;
    case "stats":
      setShare({ kbps: e.kbps, fps: e.fps });
      break;
    case "viewers":
      setShare({
        viewers: e.viewers,
        viewerLimit: typeof e.limit === "number" && e.limit > 0 ? e.limit : 0,
      });
      break;
    case "ended":
      if (e.message) report(e.message);
      setShare({ ...IDLE, viewers: [], resolution: share.resolution, frameRate: share.frameRate, error: e.message || null });
      break;
  }
}

export async function loadSources(): Promise<ShareSource[]> {
  const list = await api.shareSources();
  return list
    .filter((s) => s.kind === "window" || s.name.startsWith("\\\\.\\DISPLAY"))
    .sort((a, b) => Number(b.primary) - Number(a.primary));
}

export async function startShare(source: ShareSource, resolution: number, frameRate: number, audio: boolean) {
  if (sharing() || !voice.channelId) return;
  early = [];
  setShare({ ...IDLE, viewers: [], phase: "starting", channelId: voice.channelId, source, resolution, frameRate, audio, error: null });
  try {
    await ensureListener();
    const generation = await api.shareStart({
      channelId: voice.channelId, sourceKind: source.kind, sourceId: source.id, sourcePid: source.pid,
      resolution, frameRate, audio,
    }, voicePlatform());
    setShare("generation", generation);
    const buffered = early;
    early = [];
    for (const p of buffered) onShareEvent(p);
  } catch (e) {
    early = [];
    const msg = errorText(e);
    report(msg);
    setShare({ ...IDLE, viewers: [], resolution, frameRate, error: msg });
  }
}

export async function stopShare() {
  if (!sharing()) return;
  try {
    await api.shareStop();
  } finally {
    if (sharing()) setShare({ ...IDLE, viewers: [], resolution: share.resolution, frameRate: share.frameRate });
  }
}

export async function updateShare(resolution: number, frameRate: number) {
  if (share.phase !== "live" || share.updating) return;
  if (resolution === share.resolution && frameRate === share.frameRate) return;
  setShare({ updating: true, error: null });
  try {
    await api.shareUpdate(share.generation, resolution, frameRate);
  } catch (e) {
    const msg = errorText(e);
    report(msg);
    setShare("error", msg);
  } finally {
    setShare("updating", false);
  }
}
