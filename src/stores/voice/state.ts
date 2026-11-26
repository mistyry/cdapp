import { createSignal } from "solid-js";
import { createStore } from "solid-js/store";
import type { DenoiseMode, InputDevice, Platform } from "../../lib/api";
import { channelPlatform } from "../session/state";

export type VoicePeer = {
  id: string; name: string; avatar: string; device: string;
  micOff: boolean; headsetOff: boolean; permissionSay: boolean; serverMute: boolean; serverDeafen?: boolean;
  joinVoice?: number;
};
export type VoicePatch = Partial<Omit<VoicePeer, "avatar" | "device">> & { id: string };
export type VoicePhase = "idle" | "connecting" | "connected" | "reconnecting" | "disconnected";
export type EndReason = "left" | "replaced" | "exited" | "kicked" | "join_failed" | "lost" | "unauthorized" | "password" | "revoked";

export type LinkQuality = "good" | "fair" | "poor";
export type UpStats = { score: number; loss: number; packets: number; lost: number; bitrate: number };
export type DownStats = { packets: number; lost: number; late: number; overflow: number; underruns: number; depthMs: number };

export type VoiceEvent =
  | { type: "state"; phase: "connecting" | "connected" | "reconnecting" | "disconnected"; reason?: EndReason; message?: string;
      attempt?: number; max?: number; retry_in_ms?: number }
  | { type: "joined"; me: VoicePeer; peers: VoicePeer[] }
  | { type: "peer_joined"; peer: VoicePeer }
  | { type: "peer_left"; id: string }
  | { type: "peer_changed"; patch: VoicePatch }
  | { type: "mic"; status: MicStatus; muted: boolean; device?: string; message?: string }
  | { type: "mic_level"; level: number }
  | { type: "output"; deafened: boolean; active: boolean; device?: string; message?: string }
  | { type: "speaking"; ids: string[] }
  | { type: "link"; quality?: LinkQuality; up?: UpStats; rtt?: number; down: DownStats };
export type MicStatus = "off" | "starting" | "active" | "muted" | "denied" | "no_device" | "device_lost" | "error";
export type VoicePayload = { generation: number; channelId: string; event: VoiceEvent };

export type State = {
  channelId: string;
  platform: Platform | null;
  guildId: string;
  generation: number;
  phase: VoicePhase;
  reason: EndReason | null;
  message: string | null;
  me: VoicePeer | null;
  peers: VoicePeer[];
  attempt: number;
  maxAttempts: number;
  retryAt: number | null;
  quality: LinkQuality | null;
  rtt: number | null;
};

export const IDLE: State = { channelId: "", platform: null, guildId: "", generation: 0, phase: "idle", reason: null, message: null, me: null, peers: [], attempt: 0, maxAttempts: 0, retryAt: null, quality: null, rtt: null };

export const [voice, setVoice] = createStore<State>({ ...IDLE });
export const voicePlatform = (): Platform => voice.platform ?? (voice.channelId ? channelPlatform(voice.channelId) : "kook");
export const latencyLevel = (rtt: number) => (rtt >= 200 ? 1 : rtt >= 100 ? 2 : 3);
export const voiceActive = () => voice.phase === "connecting" || voice.phase === "connected" || voice.phase === "reconnecting";

export type Mic = {
  muted: boolean;
  status: MicStatus;
  device: string | null;
  message: string | null;
  level: number;
  busy: boolean;
};

export const MIC_IDLE = { status: "off" as MicStatus, device: null, message: null, level: 0, busy: false };
export const [mic, setMic] = createStore<Mic>({ muted: false, ...MIC_IDLE });
export const MIC_WARN_STATUSES: MicStatus[] = ["denied", "no_device", "device_lost", "error"];

export const DENOISE_MODES: { id: DenoiseMode; name: string }[] = [
  { id: "agora", name: "Agora 降噪" },
  { id: "rnnoise", name: "RNNoise" },
];
export const [denoise, setDenoiseState] = createSignal(false);
export const [denoiseMode, setDenoiseModeState] = createSignal<DenoiseMode>("agora");
export const [agoraFallback, setAgoraFallback] = createSignal(false);
export const clearAgoraFallback = () => setAgoraFallback(false);

export type Out = {
  deafened: boolean;
  active: boolean;
  device: string | null;
  message: string | null;
  busy: boolean;
  speaking: string[];
  volumes: Record<string, number>;
  shares: Record<string, number>;
  shareBeforeMute: Record<string, number>;
  denoised: Record<string, boolean>;
  master: number;
  gain: number;
};
export const OUT_IDLE = { active: false, device: null, message: null, busy: false, speaking: [] as string[] };
export const [output, setOutput] = createStore<Out>({ deafened: false, ...OUT_IDLE, volumes: {}, shares: {}, shareBeforeMute: {}, denoised: {}, master: 100, gain: 100 });

export type InputMode = "voice" | "ptt";
export const PTT_ACTION = "voice.ptt";
export const [inputMode, setInputModeState] = createSignal<InputMode>("voice");
export const [pttHeld, setPttHeld] = createSignal(false);
export const [canGoLive, setCanGoLive] = createSignal(false);
export const SHARE_VOLUME_MAX = 100;

export type DeviceList = {
  devices: InputDevice[];
  selected: string | null;
  loading: boolean;
  loaded: boolean;
  error: string | null;
};
export type DeviceOption = { id: string; label: string; title: string; isDefault: boolean };
export const LIST0: DeviceList = { devices: [], selected: null, loading: false, loaded: false, error: null };
export const [inputs, setInputs] = createStore<DeviceList>({ ...LIST0 });
export const [outputs, setOutputs] = createStore<DeviceList>({ ...LIST0 });
export const [micTest, setMicTest] = createStore({ on: false, level: 0, error: null as string | null });

const SELF_SPEAK_LEVEL = 23;
const SELF_SPEAK_HOLD_MS = 300;
const [selfSpeaking, setSelfSpeaking] = createSignal(false);
let selfSpeakTimer: ReturnType<typeof setTimeout> | undefined;

export function onSelfLevel(level: number) {
  if (level < SELF_SPEAK_LEVEL || mic.muted || output.deafened || (inputMode() === "ptt" && !pttHeld())) return;
  setSelfSpeaking(true);
  clearTimeout(selfSpeakTimer);
  selfSpeakTimer = setTimeout(() => setSelfSpeaking(false), SELF_SPEAK_HOLD_MS);
}

export function clearSelfSpeaking() {
  clearTimeout(selfSpeakTimer);
  setSelfSpeaking(false);
}

export const isSpeaking = (id: string) => (id === voice.me?.id ? selfSpeaking() : output.speaking.includes(id));
export const volumeOf = (id: string) => output.volumes[id] ?? 100;

const REASONS: Record<EndReason, string> = {
  left: "已退出语音",
  replaced: "已在其他设备加入语音",
  exited: "语音已结束",
  kicked: "已被管理员移出语音频道",
  join_failed: "加入语音失败",
  lost: "语音连接已断开",
  unauthorized: "登录已失效",
  password: "需要频道密码",
  revoked: "已失去该语音频道的权限",
};

export function voiceStatusText(): string {
  switch (voice.phase) {
    case "connecting": return "正在连接";
    case "connected": return "语音已连接";
    case "reconnecting": return voice.attempt ? `正在重连，第 ${voice.attempt}/${voice.maxAttempts} 次` : "正在重连";
    case "disconnected": return voice.reason ? REASONS[voice.reason] : "语音已断开";
    default: return "";
  }
}

export const canRejoin = () =>
  voice.phase === "disconnected" && !!voice.channelId && (voice.reason === "lost" || voice.reason === "exited" || voice.reason === "join_failed");

const QUALITY_TEXT: Record<LinkQuality, string> = { good: "良好", fair: "一般", poor: "较差" };
export const qualityText = () => (voice.quality ? QUALITY_TEXT[voice.quality] : null);
export const micFailed = () => ["denied", "no_device", "device_lost", "error"].includes(mic.status);

const MIC_TEXT: Record<MicStatus, string> = {
  off: "麦克风未开启",
  starting: "正在打开麦克风",
  active: "麦克风已开启",
  muted: "麦克风已静音",
  denied: "麦克风权限被拒绝",
  no_device: "没有可用的麦克风",
  device_lost: "麦克风已断开",
  error: "麦克风出错",
};

export function micText(): string {
  return MIC_TEXT[mic.status];
}

export function micHint(): string | null {
  switch (mic.status) {
    case "denied": return "请在系统设置的隐私与安全性中允许 cdapp 使用麦克风，然后点击重试";
    case "no_device": return "请连接麦克风后点击重试";
    case "device_lost": return mic.message ?? "麦克风已断开";
    case "error": return mic.message;
    default: return null;
  }
}

const MIC_SHORT: Partial<Record<MicStatus, string>> = {
  muted: "已静音", off: "未开启", starting: "正在启动", denied: "无权限", no_device: "无设备", device_lost: "已断开", error: "出错",
};

export function deviceSummary(): { text: string; title: string; ok: boolean } {
  const micOk = mic.status === "active" || mic.status === "muted" || mic.status === "starting";
  const micPart = mic.status === "active" ? mic.device ?? "麦克风" : MIC_SHORT[mic.status] ?? "";
  const outOk = output.deafened || output.active;
  const outPart = output.deafened ? "已关闭" : output.active ? output.device ?? "扬声器" : "未开启";
  const notes = [mic.status === "active" ? mic.message : null, output.message].filter(Boolean);
  return {
    text: `麦克风：${micPart} 扬声器：${outPart}`,
    title: [`麦克风：${micOk && mic.device ? mic.device : micText()}`, `扬声器：${outPart}`, ...notes].join("\n"),
    ok: micOk && outOk,
  };
}

export const vt = {
  hiddenAt: (typeof document !== "undefined" && document.hidden ? Date.now() : null) as number | null,
  lastHiddenMs: null as number | null,
  denoiseSeq: 0,
  modeSeq: 0,
  talkSeq: 0,
  seq: Date.now(),
  early: [] as VoicePayload[],
  joining: false,
  wanted: null as boolean | null,
  wantedDeaf: null as boolean | null,
  micBeforeDeaf: null as boolean | null,
  quietUntil: 0,
  selfJoinPending: false,
  onPassword: ((_: string) => {}) as (channelId: string) => void,
  volumeOwner: "",
  beforeMute: {} as Record<string, number>,
  masterSeq: 0,
  masterOkSeq: 0,
  masterOk: 100,
  gainSeq: 0,
  gainOkSeq: 0,
  gainOk: 100,
  switchesLoaded: false,
  switchesTouched: false,
  savedSwitches: "",
  inLoad: 0,
  outLoad: 0,
  inSeq: 0,
  outSeq: 0,
  inOk: undefined as string | null | undefined,
  outOk: undefined as string | null | undefined,
  inOkSeq: 0,
  outOkSeq: 0,
};
