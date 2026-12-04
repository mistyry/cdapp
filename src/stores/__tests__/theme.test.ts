import { afterEach, beforeEach, expect, mock, test } from "bun:test";
import { fileURLToPath } from "node:url";
import type { ThemeMode, ThemeSnapshot } from "../../lib/api";

const originalDocument = Object.getOwnPropertyDescriptor(globalThis, "document");
const originalWindow = Object.getOwnPropertyDescriptor(globalThis, "window");

let nativeTheme: "light" | "dark" = "light";
let nativeHandler: (event: { payload: "light" | "dark" }) => void;
let preferenceHandler: (event: { payload: ThemeSnapshot }) => void;
let getPreferences: () => Promise<ThemeSnapshot>;
let save: (mode: ThemeMode) => Promise<ThemeSnapshot>;
let writes: ThemeMode[];
let revision: number;
let listenerFails = false;
let instance = 0;

mock.module("@tauri-apps/api/core", () => ({
  invoke: (command: string, args?: { mode: ThemeMode }) => {
    if (command === "theme_preferences") return getPreferences();
    if (command === "set_theme_mode") {
      writes.push(args!.mode);
      return save(args!.mode);
    }
    return Promise.resolve(null);
  },
  Channel: class {},
}));
mock.module("@tauri-apps/api/event", () => ({
  listen: async (_event: string, callback: typeof preferenceHandler) => { if (listenerFails) throw new Error("监听失败"); preferenceHandler = callback; return () => {}; },
}));
mock.module("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({
    theme: async () => nativeTheme,
    onThemeChanged: async (callback: typeof nativeHandler) => { nativeHandler = callback; return () => {}; },
  }),
}));

const load = () => import(`../theme.ts?instance=${++instance}`);
const flush = () => new Promise((resolve) => setTimeout(resolve, 0));

beforeEach(() => {
  nativeTheme = "light";
  revision = 0;
  listenerFails = false;
  writes = [];
  getPreferences = async () => ({ mode: "light", revision });
  save = async (mode) => ({ mode, revision: ++revision });
  Object.defineProperty(globalThis, "document", { configurable: true, value: { documentElement: { dataset: {} } } });
  Object.defineProperty(globalThis, "window", {
    configurable: true,
    value: {
      matchMedia: (query: string) => ({
        matches: query === "(prefers-color-scheme: dark)" ? nativeTheme === "dark" : false,
      }),
    },
  });
});

afterEach(() => {
  if (originalDocument) Object.defineProperty(globalThis, "document", originalDocument);
  else Reflect.deleteProperty(globalThis, "document");
  if (originalWindow) Object.defineProperty(globalThis, "window", originalWindow);
  else Reflect.deleteProperty(globalThis, "window");
});

test("启动恢复暗色且显式选择不随系统变化", async () => {
  getPreferences = async () => ({ mode: "dark", revision: 0 });
  const theme = await load();
  await theme.initTheme();
  expect(theme.themeMode()).toBe("dark");
  expect(document.documentElement.dataset.theme).toBe("dark");
  nativeHandler({ payload: "light" });
  expect(document.documentElement.dataset.theme).toBe("dark");
});

test("跟随系统读取当前外观并响应后续变化", async () => {
  nativeTheme = "dark";
  getPreferences = async () => ({ mode: "system", revision: 0 });
  const theme = await load();
  await theme.initTheme();
  expect(theme.themeMode()).toBe("system");
  expect(document.documentElement.dataset.theme).toBe("dark");
  nativeHandler({ payload: "light" });
  expect(document.documentElement.dataset.theme).toBe("light");
});

test("跨窗口偏好同步且忽略过期快照", async () => {
  const theme = await load();
  await theme.initTheme();
  preferenceHandler({ payload: { mode: "dark", revision: 2 } });
  await flush();
  preferenceHandler({ payload: { mode: "light", revision: 1 } });
  await flush();
  expect(theme.themeMode()).toBe("dark");
  expect(document.documentElement.dataset.theme).toBe("dark");
});

test("快速选择按顺序保存并保持最后一次选择", async () => {
  const theme = await load();
  await theme.initTheme();
  let finish!: (snapshot: ThemeSnapshot) => void;
  save = (mode) => mode === "dark" ? new Promise((resolve) => { finish = resolve; }) : Promise.resolve({ mode, revision: 2 });
  const first = theme.setThemeMode("dark");
  const second = theme.setThemeMode("system");
  await flush();
  expect(writes).toEqual(["dark"]);
  expect(theme.themeSaving()).toBe(true);
  finish({ mode: "dark", revision: 1 });
  await Promise.all([first, second]);
  expect(writes).toEqual(["dark", "system"]);
  expect(theme.themeMode()).toBe("system");
  expect(theme.themeSaving()).toBe(false);
});

test("保存失败保留已生效主题并提示错误", async () => {
  const theme = await load();
  await theme.initTheme();
  await theme.setThemeMode("dark");
  save = async () => { throw new Error("磁盘不可写"); };
  await theme.setThemeMode("light");
  expect(theme.themeMode()).toBe("dark");
  expect(document.documentElement.dataset.theme).toBe("dark");
  expect(theme.themeError()).toBe("磁盘不可写");
  expect(theme.themeSaving()).toBe(false);
});

test("启动读取迟到不会覆盖期间的选择或较新广播", async () => {
  let finish!: (snapshot: ThemeSnapshot) => void;
  getPreferences = () => new Promise((resolve) => { finish = resolve; });
  const theme = await load();
  const booting = theme.initTheme();
  await flush();
  preferenceHandler({ payload: { mode: "dark", revision: 2 } });
  finish({ mode: "light", revision: 0 });
  await booting;
  expect(theme.themeMode()).toBe("dark");
  revision = 2;
  await theme.setThemeMode("light");
  expect(theme.themeMode()).toBe("light");
});

test("读取失败不阻止启动并可通过设置恢复", async () => {
  getPreferences = async () => { throw new Error("读取失败"); };
  const theme = await load();
  await theme.initTheme();
  expect(theme.themeMode()).toBe("light");
  expect(theme.themeError()).toBe("读取失败");
  await theme.setThemeMode("dark");
  expect(theme.themeMode()).toBe("dark");
  expect(theme.themeError()).toBeNull();
});


test("监听注册失败仍恢复保存的主题", async () => {
  listenerFails = true;
  getPreferences = async () => ({ mode: "dark", revision: 0 });
  const theme = await load();
  await theme.initTheme();
  expect(theme.themeMode()).toBe("dark");
  expect(document.documentElement.dataset.theme).toBe("dark");
  expect(theme.themeError()).toBe("监听失败");
});


test("初始化尚未完成时的选择在读取后保存", async () => {
  let finish!: (snapshot: ThemeSnapshot) => void;
  getPreferences = () => new Promise((resolve) => { finish = resolve; });
  const theme = await load();
  const choosing = theme.setThemeMode("dark");
  await flush();
  expect(writes).toEqual([]);
  finish({ mode: "light", revision: 0 });
  await choosing;
  expect(writes).toEqual(["dark"]);
  expect(theme.themeMode()).toBe("dark");
  expect(document.documentElement.dataset.theme).toBe("dark");
});


test("保存失败重新通知控件恢复原来选项", async () => {
  const child = Bun.spawn({
    cmd: [process.execPath, "--conditions=browser", "-e", `
      import { mock } from "bun:test";
      import { Window } from "happy-dom";
      import { createEffect, createRoot } from "solid-js";
      const page = new Window();
      globalThis.document = page.document;
      globalThis.window = page;
      mock.module("@tauri-apps/api/core", () => ({
        invoke: async (command) => {
          if (command === "theme_preferences") return { mode: "light", revision: 0 };
          throw new Error("磁盘不可写");
        },
        Channel: class {},
      }));
      mock.module("@tauri-apps/api/event", () => ({ listen: async () => () => {} }));
      mock.module("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ theme: async () => "light", onThemeChanged: async () => () => {} }) }));
      const theme = await import("./src/stores/theme.ts");
      await theme.initTheme();
      const select = document.createElement("select");
      for (const value of ["light", "dark", "system"]) {
        const option = document.createElement("option");
        option.value = value;
        select.append(option);
      }
      document.body.append(select);
      let runs = 0;
      const dispose = createRoot((dispose) => {
        createEffect(() => {
          const value = theme.themeMode();
          runs++;
          queueMicrotask(() => { select.value = value; });
        });
        return dispose;
      });
      await new Promise((resolve) => setTimeout(resolve, 0));
      select.value = "dark";
      await theme.setThemeMode(select.value);
      await new Promise((resolve) => setTimeout(resolve, 0));
      console.log(JSON.stringify({ mode: theme.themeMode(), dom: select.value, painted: document.documentElement.dataset.theme, runs }));
      dispose();
      await page.happyDOM.close();
    `],
    cwd: fileURLToPath(new URL("../../../", import.meta.url)),
    stdout: "pipe",
    stderr: "pipe",
  });
  const output = await new Response(child.stdout).text();
  const error = await new Response(child.stderr).text();
  expect(await child.exited).toBe(0);
  expect(error).toBe("");
  expect(JSON.parse(output)).toEqual({ mode: "light", dom: "light", painted: "light", runs: 2 });
});

test("原生透明材质状态随快照同步且在降低透明度或悬浮窗时自动回退", async () => {
  const listeners = new Map<string, Set<() => void>>();
  let reduced = false;
  Object.defineProperty(globalThis, "window", {
    configurable: true,
    value: {
      matchMedia: (query: string) => ({
        media: query,
        get matches() {
          if (query === "(prefers-color-scheme: dark)") return nativeTheme === "dark";
          if (query === "(prefers-reduced-transparency: reduce)") return reduced;
          return false;
        },
        addEventListener: (_type: string, fn: () => void) => {
          let set = listeners.get(query);
          if (!set) { set = new Set(); listeners.set(query, set); }
          set.add(fn);
        },
        removeEventListener: (_type: string, fn: () => void) => { listeners.get(query)?.delete(fn); },
      }),
    },
  });
  getPreferences = async () => ({ mode: "dark", revision: 0, backdrop: true });
  const theme = await load();
  theme.initBackdrop();
  await theme.initTheme();
  expect(theme.backdropActive()).toBe(true);
  expect("backdrop" in document.documentElement.dataset).toBe(true);

  reduced = true;
  for (const fn of listeners.get("(prefers-reduced-transparency: reduce)") ?? []) fn();
  expect(theme.backdropActive()).toBe(false);
  expect("backdrop" in document.documentElement.dataset).toBe(false);

  reduced = false;
  for (const fn of listeners.get("(prefers-reduced-transparency: reduce)") ?? []) fn();
  expect(theme.backdropActive()).toBe(true);
  expect("backdrop" in document.documentElement.dataset).toBe(true);

  preferenceHandler({ payload: { mode: "dark", revision: 1, backdrop: false } });
  await flush();
  expect(theme.backdropActive()).toBe(false);
  expect("backdrop" in document.documentElement.dataset).toBe(false);

  document.documentElement.dataset.pip = "";
  preferenceHandler({ payload: { mode: "dark", revision: 2, backdrop: true } });
  await flush();
  expect(theme.backdropActive()).toBe(false);
  expect("backdrop" in document.documentElement.dataset).toBe(false);
});
