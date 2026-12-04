import { mock } from "bun:test";

export type WatchCall = { cmd: string; args: any };

export const watchMockState = {
  calls: [] as WatchCall[],
  stored: {} as Record<string, unknown>,
  pipFails: false,
  holdStart: null as ((g: number) => void) | null,
  watchStartError: null as unknown,
  stopGate: null as Promise<void> | null,
  fullscreenGate: null as Promise<void> | null,
  pipCloseGate: null as Promise<void> | null,
  pushes: [] as ArrayBuffer[],
  attached: [] as (HTMLCanvasElement | null)[],
  handlers: new Map<string, (e: { payload: unknown }) => void>(),
};

export function installWatchMocks() {
  mock.module("@tauri-apps/api/core", () => ({
    invoke: (cmd: string, args: any) => {
      watchMockState.calls.push({ cmd, args });
      if (cmd === "account_state") return Promise.resolve(watchMockState.stored);
      if (cmd === "watch_start") {
        if (watchMockState.watchStartError !== null) {
          const err = watchMockState.watchStartError;
          watchMockState.watchStartError = null;
          return Promise.reject(err);
        }
        return watchMockState.holdStart
          ? new Promise((r) => (watchMockState.holdStart = r))
          : Promise.resolve(7);
      }
      if (cmd === "watch_stop" && watchMockState.stopGate) {
        return watchMockState.stopGate.then(() => null);
      }
      if (cmd === "watch_pip_close" && watchMockState.pipCloseGate) {
        return watchMockState.pipCloseGate.then(() => null);
      }
      if (cmd === "watch_pip_open" && watchMockState.pipFails) {
        return Promise.reject(new Error("pip"));
      }
      return Promise.resolve(null);
    },
    Channel: class {
      onmessage: ((b: unknown) => void) | null = null;
    },
  }));
  mock.module("@tauri-apps/api/event", () => ({
    listen: async (name: string, cb: (e: { payload: unknown }) => void) => {
      watchMockState.handlers.set(name, cb);
      return () => {};
    },
    emit: async () => {},
  }));
  mock.module("@tauri-apps/api/window", () => ({
    getCurrentWindow: () => ({
      setFullscreen: async () => {
        if (watchMockState.fullscreenGate) await watchMockState.fullscreenGate;
      },
    }),
  }));
  mock.module("../../../lib/screenDecoder", () => ({
    ScreenDecoder: class {
      attach(c: HTMLCanvasElement | null) {
        watchMockState.attached.push(c);
      }
      push(b: ArrayBuffer) {
        watchMockState.pushes.push(b);
      }
      close() {}
    },
  }));
  mock.module("../../session", () => ({ liveOf: () => ({}) }));
}

export function resetWatchMockState() {
  watchMockState.calls.length = 0;
  watchMockState.stored = {};
  watchMockState.pipFails = false;
  watchMockState.holdStart = null;
  watchMockState.watchStartError = null;
  watchMockState.stopGate = null;
  watchMockState.fullscreenGate = null;
  watchMockState.pipCloseGate = null;
}

export const flush = () => new Promise((r) => setTimeout(r, 0));
