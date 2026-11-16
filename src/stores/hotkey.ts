import { createStore, produce, reconcile } from "solid-js/store";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { api, errorText, type HotkeyEntry } from "../lib/api";
import { isMac } from "../lib/platform";

export type HotkeyTarget = { id: string; name: string; group: string };

type State = {
  targets: HotkeyTarget[];
  entries: Record<string, HotkeyEntry>;
  recording: string | null;
  error: string | null;
  rejected: string | null;
};

export const [hotkeys, setHotkeys] = createStore<State>({ targets: [], entries: {}, recording: null, error: null, rejected: null });

export function registerHotkeyTarget(t: HotkeyTarget) {
  setHotkeys("targets", produce((list) => {
    const i = list.findIndex((x) => x.id === t.id);
    if (i >= 0) list[i] = { ...t };
    else list.push({ ...t });
  }));
}

export async function unregisterHotkeyTarget(id: string, opts: { unbind?: boolean } = {}) {
  setHotkeys("targets", (list) => list.filter((x) => x.id !== id));
  if (hotkeys.recording === id) await stopRecording();
  if (opts.unbind) await bindHotkey(id, null);
}

export function targetName(id: string): string {
  return hotkeys.targets.find((t) => t.id === id)?.name ?? id;
}

export function targetGroups(): { group: string; targets: HotkeyTarget[] }[] {
  const out: { group: string; targets: HotkeyTarget[] }[] = [];
  for (const t of hotkeys.targets) {
    const g = out.find((x) => x.group === t.group);
    if (g) g.targets.push(t);
    else out.push({ group: t.group, targets: [t] });
  }
  return out;
}

type Handler = (action: string, down: boolean) => void;
type Route = { pattern: string; fn: Handler };
const routes: Route[] = [];

export function onHotkey(pattern: string, fn: (action: string) => void) {
  routes.push({ pattern, fn: (a, down) => { if (down) fn(a); } });
}

export function onHotkeyHold(pattern: string, fn: Handler) {
  routes.push({ pattern, fn });
}

export function routeOf(action: string): Handler | null {
  let best: Route | null = null;
  for (const r of routes) {
    const hit = r.pattern === action || (r.pattern.endsWith(".") && action.startsWith(r.pattern));
    if (hit && (!best || r.pattern.length > best.pattern.length)) best = r;
  }
  return best?.fn ?? null;
}

export type Trigger = string | { action: string; down: boolean };

export function dispatchHotkey(t: Trigger) {
  const { action, down } = typeof t === "string" ? { action: t, down: true } : t;
  if (down && hotkeys.recording) return;
  routeOf(action)?.(action, down);
}

const releasers: (() => void)[] = [];
export function onHotkeyReset(fn: () => void) {
  releasers.push(fn);
}
export function releaseHeld() {
  for (const f of releasers) f();
}

function applyEntries(list: HotkeyEntry[] | null | undefined) {
  const map: Record<string, HotkeyEntry> = {};
  for (const e of list ?? []) map[e.action] = e;
  setHotkeys("entries", reconcile(map));
  for (const f of statusWatchers) f();
}
export { applyEntries as applyHotkeyEntries };

const statusWatchers: (() => void)[] = [];
export function onHotkeyStatus(fn: () => void) {
  statusWatchers.push(fn);
}

let listening: Promise<UnlistenFn[]> | null = null;
export function watchHotkeys() {
  listening ??= Promise.allSettled([
    listen<HotkeyEntry[]>("hotkey://status", ({ payload }) => applyEntries(payload)),
    listen<Trigger>("hotkey://trigger", ({ payload }) => dispatchHotkey(payload)),
  ]).then((rs) => {
    const failed = rs.find((r): r is PromiseRejectedResult => r.status === "rejected");
    if (!failed) return rs.map((r) => (r as PromiseFulfilledResult<UnlistenFn>).value);
    for (const r of rs) if (r.status === "fulfilled") r.value();
    listening = null;
    throw failed.reason;
  });
  return listening;
}

export async function loadHotkeys() {
  try {
    await watchHotkeys();
    await api.hotkeyReload();
    applyEntries(await api.hotkeyList());
  } catch (e) {
    setHotkeys("error", errorText(e));
  }
}

export async function refreshHotkeys() {
  try {
    await watchHotkeys();
    applyEntries(await api.hotkeyList());
  } catch (e) {
    setHotkeys("error", errorText(e));
  }
}

const MODIFIER_CODES = new Set(["ShiftLeft", "ShiftRight", "ControlLeft", "ControlRight", "AltLeft", "AltRight", "MetaLeft", "MetaRight", "OSLeft", "OSRight"]);

const NAMED_KEYS = new Set([
  "Backquote", "Backslash", "BracketLeft", "BracketRight", "Comma", "Equal", "Minus", "Period", "Quote", "Semicolon", "Slash", "IntlBackslash",
  "Backspace", "Delete", "Insert", "Home", "End", "PageUp", "PageDown", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight",
  "Enter", "Space", "Tab", "Escape", "CapsLock", "NumLock", "ScrollLock", "PrintScreen", "Pause", "ContextMenu",
  "NumpadAdd", "NumpadSubtract", "NumpadMultiply", "NumpadDivide", "NumpadDecimal", "NumpadEnter", "NumpadClear", "NumpadEqual", "NumpadComma",
  "MediaPlayPause", "MediaStop", "MediaTrackNext", "MediaTrackPrevious",
]);

export function supportedCode(code: string): boolean {
  return NAMED_KEYS.has(code) || /^(Key[A-Z]|Digit[0-9]|Numpad[0-9]|F([1-9]|1[0-9]|2[0-4]))$/.test(code);
}

export type Captured = { combo: string } | { unsupported: true } | null;

export function capture(e: Pick<KeyboardEvent, "code" | "shiftKey" | "ctrlKey" | "altKey" | "metaKey">): Captured {
  if (!e.code || MODIFIER_CODES.has(e.code)) return null;
  if (!supportedCode(e.code)) return { unsupported: true };
  const parts: string[] = [];
  if (e.shiftKey) parts.push("shift");
  if (e.ctrlKey) parts.push("control");
  if (e.altKey) parts.push("alt");
  if (e.metaKey) parts.push("super");
  parts.push(e.code);
  return { combo: parts.join("+") };
}

export function comboOf(e: Pick<KeyboardEvent, "code" | "shiftKey" | "ctrlKey" | "altKey" | "metaKey">): string | null {
  const c = capture(e);
  return c && "combo" in c ? c.combo : null;
}

export function isBoundCombo(e: Pick<KeyboardEvent, "code" | "shiftKey" | "ctrlKey" | "altKey" | "metaKey">): boolean {
  const combo = comboOf(e);
  if (!combo) return false;
  return Object.values(hotkeys.entries).some((x) => x.status !== "invalid" && x.keys === combo);
}

export function guardBoundKeys(e: KeyboardEvent) {
  if (hotkeys.recording || !isBoundCombo(e)) return;
  e.preventDefault();
  e.stopPropagation();
}

export function installHotkeyGuard(target: Pick<Window, "addEventListener" | "removeEventListener"> = window) {
  target.addEventListener("keydown", guardBoundKeys, true);
  target.addEventListener("keyup", guardBoundKeys, true);
  return () => {
    target.removeEventListener("keydown", guardBoundKeys, true);
    target.removeEventListener("keyup", guardBoundKeys, true);
  };
}

export function keysLabel(keys: string, mac = isMac): string {
  const mods: Record<string, string> = { shift: "Shift", control: "Ctrl", alt: mac ? "Option" : "Alt", super: mac ? "⌘" : "Win" };
  return keys
    .split("+")
    .map((k) => {
      const low = k.toLowerCase();
      if (mods[low]) return mods[low];
      if (/^Key[A-Z]$/.test(k)) return k.slice(3);
      if (/^Digit\d$/.test(k)) return k.slice(5);
      if (k.startsWith("Numpad")) return `Num ${k.slice(6)}`;
      if (k.startsWith("Arrow")) return k.slice(5);
      return k;
    })
    .join(" + ");
}

export function statusText(e: HotkeyEntry | undefined): string | null {
  if (!e) return null;
  switch (e.status) {
    case "registered": return null;
    case "suspended": return null;
    case "invalid": return "组合键无效";
    case "duplicate": return `与${targetName(e.with)}冲突`;
    case "failed": return "快捷键监听不可用";
  }
}

let tokenSeq = 0;
let pending: { token: number; ready: Promise<void> } | null = null;

export function startRecording(action: string) {
  const token = ++tokenSeq;
  releaseHeld();
  setHotkeys({ recording: action, error: null, rejected: null });
  const ready = api.hotkeySuspend(true, token).then(
    (list) => { if (pending?.token === token) applyEntries(list); },
    async (e) => {
      if (pending?.token !== token) return;
      pending = null;
      setHotkeys({ recording: null, rejected: null, error: errorText(e) });
      try {
        applyEntries(await api.hotkeySuspend(false, token));
      } catch {}
    },
  );
  pending = { token, ready };
  return ready;
}

export async function stopRecording() {
  const p = pending;
  pending = null;
  if (hotkeys.recording) setHotkeys({ recording: null, rejected: null });
  if (!p) return;
  await p.ready;
  try {
    applyEntries(await api.hotkeySuspend(false, p.token));
  } catch (e) {
    setHotkeys("error", errorText(e));
  }
}

export function rejectKey() {
  setHotkeys("rejected", "不支持该按键");
}

export async function bindHotkey(action: string, keys: string | null) {
  await stopRecording();
  setHotkeys("error", null);
  try {
    applyEntries(await api.hotkeyBind(action, keys));
  } catch (e) {
    setHotkeys("error", errorText(e));
  }
}
