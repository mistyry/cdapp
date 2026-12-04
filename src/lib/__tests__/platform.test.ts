import { expect, test } from "bun:test";
import { applyBackdrop, dragAttr, hasBackdrop, platformOf, prefersReducedTransparency, watchReducedTransparency } from "../platform";

test("按 WebView 的 UA 判定平台", () => {
  expect(platformOf("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)")).toBe("macos");
  expect(platformOf("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36 Edg/142.0.0.0")).toBe("windows");
  expect(platformOf("Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko)")).toBe("linux");
  expect(platformOf("Bun/1.4.4")).toBe("other");
});

test("不叠加标题栏时不输出拖拽区", () => {
  expect(dragAttr(false, "")).toBeUndefined();
  expect(dragAttr(false, "deep")).toBeUndefined();
  expect(dragAttr(true, "deep")).toBe("deep");
});

test("系统材质：macOS 始终有，Windows 按系统版本判定，失败按不支持", async () => {
  const nav = globalThis.navigator as unknown as Record<string, unknown>;
  const saved = nav.userAgentData;
  const ua = (platformVersion: string | Error) => ({
    getHighEntropyValues: () => (platformVersion instanceof Error ? Promise.reject(platformVersion) : Promise.resolve({ platformVersion })),
  });
  try {
    expect(await hasBackdrop("macos")).toBe(true);
    expect(await hasBackdrop("linux")).toBe(false);
    nav.userAgentData = ua("15.0.0");
    expect(await hasBackdrop("windows")).toBe(true);
    nav.userAgentData = ua("10.0.0");
    expect(await hasBackdrop("windows")).toBe(false);
    nav.userAgentData = ua(new Error("denied"));
    expect(await hasBackdrop("windows")).toBe(false);
    nav.userAgentData = undefined;
    expect(await hasBackdrop("windows")).toBe(false);
  } finally {
    nav.userAgentData = saved;
  }
});

test("系统降低透明度或强制对比度时禁用透明材质并响应动态变化", async () => {
  const originalWindow = Object.getOwnPropertyDescriptor(globalThis, "window");
  const originalDocument = Object.getOwnPropertyDescriptor(globalThis, "document");
  const nav = globalThis.navigator as unknown as Record<string, unknown>;
  const savedUa = nav.userAgentData;
  const listeners = new Map<string, Set<() => void>>();
  const state: Record<string, boolean> = {
    "(prefers-reduced-transparency: reduce)": false,
    "(forced-colors: active)": false,
  };
  const dataset: Record<string, string> = {};
  Object.defineProperty(globalThis, "document", { configurable: true, value: { documentElement: { dataset } } });
  Object.defineProperty(globalThis, "window", {
    configurable: true,
    value: {
      matchMedia: (query: string) => ({
        media: query,
        get matches() { return Boolean(state[query]); },
        addEventListener: (_type: string, fn: () => void) => {
          let set = listeners.get(query);
          if (!set) { set = new Set(); listeners.set(query, set); }
          set.add(fn);
        },
        removeEventListener: (_type: string, fn: () => void) => { listeners.get(query)?.delete(fn); },
      }),
    },
  });
  nav.userAgentData = { getHighEntropyValues: () => Promise.resolve({ platformVersion: "15.0.0" }) };
  try {
    expect(prefersReducedTransparency()).toBe(false);
    expect(await hasBackdrop("macos")).toBe(true);
    expect(await hasBackdrop("windows")).toBe(true);
    expect(applyBackdrop(true)).toBe(true);
    expect("backdrop" in dataset).toBe(true);

    let notified = 0;
    const stop = watchReducedTransparency(() => {
      notified++;
      applyBackdrop(true);
    });

    state["(prefers-reduced-transparency: reduce)"] = true;
    for (const fn of listeners.get("(prefers-reduced-transparency: reduce)") ?? []) fn();
    expect(notified).toBe(1);
    expect(prefersReducedTransparency()).toBe(true);
    expect(await hasBackdrop("macos")).toBe(false);
    expect(await hasBackdrop("windows")).toBe(false);
    expect("backdrop" in dataset).toBe(false);

    state["(prefers-reduced-transparency: reduce)"] = false;
    state["(forced-colors: active)"] = true;
    for (const fn of listeners.get("(forced-colors: active)") ?? []) fn();
    expect(notified).toBe(2);
    expect("backdrop" in dataset).toBe(false);

    state["(forced-colors: active)"] = false;
    for (const fn of listeners.get("(forced-colors: active)") ?? []) fn();
    expect(notified).toBe(3);
    expect("backdrop" in dataset).toBe(true);

    stop();
    expect(applyBackdrop(false)).toBe(false);
    expect("backdrop" in dataset).toBe(false);
  } finally {
    nav.userAgentData = savedUa;
    if (originalWindow) Object.defineProperty(globalThis, "window", originalWindow);
    else Reflect.deleteProperty(globalThis, "window");
    if (originalDocument) Object.defineProperty(globalThis, "document", originalDocument);
    else Reflect.deleteProperty(globalThis, "document");
  }
});
