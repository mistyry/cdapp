import { expect, mock, test } from "bun:test";

let attempts = 0;
let finish!: (value: unknown) => void;
mock.module("@tauri-apps/api/core", () => ({
  invoke: async (cmd: string) => {
    if (cmd === "share_sdk_sync") {
      attempts++;
      return new Promise((r) => { finish = r; });
    }
    return null;
  },
  Channel: class { onmessage = null; },
}));
const { retryShareSdk, shareSdkReady, shareSdkState } = await import("../sounds");

test("组件初始化并发去重且失败后可重试", async () => {
  const first = retryShareSdk();
  const duplicate = retryShareSdk();
  expect(first).toBe(duplicate);
  expect(attempts).toBe(1);
  finish({ status: "unavailable", message: "网络不可用" });
  await first;
  expect(shareSdkState.phase).toBe("failed");
  expect(shareSdkReady()).toBe(false);
  const retry = retryShareSdk();
  expect(attempts).toBe(2);
  finish({ status: "ready", version: "1" });
  await retry;
  expect(shareSdkState.phase).toBe("ready");
  expect(shareSdkReady()).toBe(true);
});
