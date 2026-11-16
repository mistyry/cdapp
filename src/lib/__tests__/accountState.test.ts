import { afterEach, beforeEach, expect, mock, test } from "bun:test";

const originalStorage = Object.getOwnPropertyDescriptor(globalThis, "localStorage");
const values = new Map<string, string>();
let stored: Record<string, unknown> = {};
let save: ((value: unknown) => Promise<void>) | null = null;
let writes = 0;
let read: (() => Promise<Record<string, unknown>>) | null = null;
mock.module("@tauri-apps/api/core", () => ({
  invoke: async (cmd: string, args: any) => {
    if (cmd === "account_state") return read ? read() : { ...stored };
    if (cmd === "set_account_state") {
      writes++;
      await save?.(args.value);
      stored[args.key] = args.value;
    }
    return null;
  },
  Channel: class {},
}));
const { readAccount, writeAccount, forgetAccountCache } = await import("../accountState");
const key = "cdapp.emoji.recent.me";
const legacy = '["legacy"]';

beforeEach(() => {
  forgetAccountCache();
  values.clear();
  stored = {};
  save = null;
  read = null;
  writes = 0;
  Object.defineProperty(globalThis, "localStorage", { configurable: true, writable: true, value: {
    getItem: (k: string) => values.get(k) ?? null,
    removeItem: (k: string) => values.delete(k),
  } });
});

afterEach(() => {
  if (originalStorage) Object.defineProperty(globalThis, "localStorage", originalStorage);
  else Reflect.deleteProperty(globalThis, "localStorage");
});

test("旧数据写入失败时保留原值并在下次读取重试", async () => {
  values.set(key, legacy);
  save = async () => { throw new Error("disk"); };
  expect(await readAccount("me", "emojiRecent")).toEqual(["legacy"]);
  expect(values.get(key)).toBe(legacy);
  expect(stored).toEqual({});
  forgetAccountCache();
  save = null;
  expect(await readAccount("me", "emojiRecent")).toEqual(["legacy"]);
  expect(stored.emojiRecent).toEqual(["legacy"]);
  expect(values.has(key)).toBe(false);
  expect(writes).toBe(2);
});

test("等待后端保存期间不删除旧数据且不删除期间变化的原值", async () => {
  values.set(key, legacy);
  let release!: () => void;
  save = () => new Promise<void>((resolve) => { release = resolve; });
  const loading = readAccount("me", "emojiRecent");
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(values.get(key)).toBe(legacy);
  values.set(key, '["newer"]');
  release();
  await loading;
  expect(values.get(key)).toBe('["newer"]');
  expect(stored.emojiRecent).toEqual(["legacy"]);
});

test("损坏旧数据保留且不覆盖后端已有值", async () => {
  values.set(key, "broken");
  expect(await readAccount("me", "emojiRecent")).toBeUndefined();
  expect(values.get(key)).toBe("broken");
  expect(writes).toBe(0);
  forgetAccountCache();
  values.set(key, legacy);
  stored = { emojiRecent: ["current"] };
  expect(await readAccount("me", "emojiRecent")).toEqual(["current"]);
  expect(writes).toBe(0);
  expect(values.get(key)).toBe(legacy);
});


test("读取旧快照期间的新写入不会被旧版本地数据覆盖", async () => {
  const folders = "cdapp.folders.open.me";
  values.set(folders, '["old"]');
  let release!: (state: Record<string, unknown>) => void;
  read = () => new Promise((resolve) => { release = resolve; });
  const loading = readAccount("me", "openFolders");
  writeAccount("me", "openFolders", ["new"]);
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(stored.openFolders).toEqual(["new"]);
  release({});
  expect(await loading).toEqual(["new"]);
  expect(stored.openFolders).toEqual(["new"]);
  expect(values.get(folders)).toBe('["old"]');
  expect(writes).toBe(1);
});

test("旧数据保存已在途时新写入按顺序完成", async () => {
  values.set(key, legacy);
  let release!: () => void;
  save = (value) => (value as string[])[0] === "legacy" ? new Promise((resolve) => { release = resolve; }) : Promise.resolve();
  const loading = readAccount("me", "emojiRecent");
  await new Promise((resolve) => setTimeout(resolve, 0));
  writeAccount("me", "emojiRecent", ["new"]);
  expect(writes).toBe(1);
  release();
  expect(await loading).toEqual(["new"]);
  await new Promise((resolve) => setTimeout(resolve, 0));
  expect(stored.emojiRecent).toEqual(["new"]);
  expect(values.has(key)).toBe(false);
  expect(writes).toBe(2);
});

test("清除缓存后的迟到读取不再迁移旧数据", async () => {
  values.set(key, legacy);
  let release!: (state: Record<string, unknown>) => void;
  read = () => new Promise((resolve) => { release = resolve; });
  const old = readAccount("me", "emojiRecent");
  forgetAccountCache();
  read = null;
  writeAccount("me", "emojiRecent", ["new"]);
  release({});
  await old;
  expect(await readAccount("me", "emojiRecent")).toEqual(["new"]);
  expect(stored.emojiRecent).toEqual(["new"]);
  expect(values.get(key)).toBe(legacy);
  expect(writes).toBe(1);
});
