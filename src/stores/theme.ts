import { createSignal } from "solid-js";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, errorText, type ThemeMode, type ThemeSnapshot } from "../lib/api";
import { applyBackdrop, hasBackdrop, watchReducedTransparency } from "../lib/platform";

export type { ThemeMode } from "../lib/api";
export const [themeMode, updateMode] = createSignal<ThemeMode>("light", { equals: false });
export const [themeError, updateError] = createSignal<string | null>(null);
export const [themeSaving, updateSaving] = createSignal(false);
export const [backdropActive, updateBackdrop] = createSignal(false);

let confirmed: ThemeSnapshot = { mode: "light", revision: -1 };
let initializing: Promise<void> | null = null;
let writes = Promise.resolve();
let request = 0;
let nativeChange = 0;
let backdropWatching = false;
let heuristicBackdrop = false;
let nativeBackdrop: boolean | null = null;

function paint(theme: "light" | "dark") {
  document.documentElement.dataset.theme = theme;
}

function paintBackdrop() {
  if (typeof document !== "undefined" && "pip" in document.documentElement.dataset) {
    delete document.documentElement.dataset.backdrop;
    updateBackdrop(false);
    return;
  }
  const supported = nativeBackdrop ?? heuristicBackdrop;
  updateBackdrop(applyBackdrop(supported));
}

export function initBackdrop(): void {
  if (backdropWatching) return;
  backdropWatching = true;
  watchReducedTransparency(paintBackdrop);
  void hasBackdrop().then((ok) => {
    heuristicBackdrop = ok;
    if (nativeBackdrop === null) paintBackdrop();
  });
}

function bounded<T>(work: Promise<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("主题设置读取超时")), 3000);
    work.then((value) => { clearTimeout(timer); resolve(value); }, (error) => { clearTimeout(timer); reject(error); });
  });
}

async function apply(mode: ThemeMode) {
  updateMode(mode);
  const current = ++nativeChange;
  if (mode !== "system") {
    paint(mode);
    return;
  }
  try {
    const theme = await bounded(getCurrentWindow().theme());
    if (current === nativeChange && themeMode() === "system") paint(theme === "dark" ? "dark" : "light");
  } catch {
    if (current === nativeChange && themeMode() === "system") paint(window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light");
  }
}

async function accept(snapshot: ThemeSnapshot) {
  if (snapshot.revision < confirmed.revision) return;
  confirmed = snapshot;
  if (typeof snapshot.backdrop === "boolean") {
    nativeBackdrop = snapshot.backdrop;
    paintBackdrop();
  }
  if (!themeSaving()) await apply(snapshot.mode);
}

export function initTheme(): Promise<void> {
  initializing ??= (async () => {
    try {
      const listeners = await bounded(Promise.allSettled([
        listen<ThemeSnapshot>("theme://changed", ({ payload }) => { void accept(payload); }),
        getCurrentWindow().onThemeChanged(({ payload }) => {
          ++nativeChange;
          if (themeMode() === "system") paint(payload === "dark" ? "dark" : "light");
        }),
      ]));
      const failed = listeners.find((result) => result.status === "rejected");
      if (failed?.status === "rejected") updateError(errorText(failed.reason));
    } catch (error) {
      updateError(errorText(error));
    }
    try {
      await accept(await bounded(api.themePreferences()));
    } catch (error) {
      updateError(errorText(error));
      if (!themeSaving()) await apply(confirmed.mode);
    }
  })();
  return initializing;
}

export function setThemeMode(mode: ThemeMode): Promise<void> {
  const mine = ++request;
  updateError(null);
  updateSaving(true);
  const pending = writes.then(async () => {
    await initTheme();
    try {
      await accept(await api.setThemeMode(mode));
    } catch (error) {
      if (mine === request) updateError(errorText(error));
    } finally {
      if (mine === request) {
        updateSaving(false);
        await apply(confirmed.mode);
      }
    }
  });
  writes = pending.catch(() => {});
  return writes;
}
