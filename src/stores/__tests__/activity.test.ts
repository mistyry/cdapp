import { beforeAll, beforeEach, expect, mock, test } from "bun:test";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import type {
  ActivityPrefs,
  ActivityStatus,
  CustomActivityItem,
  RunningAppCandidate,
} from "../../lib/api";

let getPrefs: () => Promise<ActivityPrefs>;
let savePrefs: (prefs: ActivityPrefs) => Promise<ActivityPrefs>;
let getStatus: () => Promise<ActivityStatus>;
let getRunning: () => Promise<RunningAppCandidate[]>;
let getCustom: () => Promise<CustomActivityItem[]>;
let saveCustom: (
  processName: string,
  displayName: string,
  preserveHidden?: boolean,
) => Promise<CustomActivityItem[]>;
let hideCustom: (processName: string, hidden: boolean) => Promise<CustomActivityItem[]>;
let deleteCustom: (processName: string) => Promise<CustomActivityItem[]>;
let writes: ActivityPrefs[] = [];
let saveCalls: Array<{ processName: string; displayName: string; preserveHidden?: boolean }> = [];
let instance = 0;

function installActivityMocks() {
  mock.module("@tauri-apps/api/core", () => ({
    invoke: (
      cmd: string,
      args?: {
        prefs?: ActivityPrefs;
        processName?: string;
        displayName?: string;
        preserveHidden?: boolean;
        hidden?: boolean;
      },
    ) => {
      if (cmd === "activity_prefs") return getPrefs();
      if (cmd === "set_activity_prefs") {
        writes.push(args!.prefs!);
        return savePrefs(args!.prefs!);
      }
      if (cmd === "activity_status") return getStatus();
      if (cmd === "activity_running_processes") return getRunning();
      if (cmd === "activity_custom_games") return getCustom();
      if (cmd === "activity_save_custom_game") {
        saveCalls.push({
          processName: args!.processName!,
          displayName: args!.displayName!,
          preserveHidden: args?.preserveHidden,
        });
        return saveCustom(args!.processName!, args!.displayName!, args?.preserveHidden);
      }
      if (cmd === "activity_set_custom_game_hidden") return hideCustom(args!.processName!, args!.hidden!);
      if (cmd === "activity_delete_custom_game") return deleteCustom(args!.processName!);
      return Promise.resolve(null);
    },
    Channel: class {},
  }));
}

const load = () => import(`../activity.ts?instance=${++instance}`) as Promise<typeof import("../activity")>;
const flush = () => new Promise((r) => setTimeout(r, 0));

beforeAll(() => installActivityMocks());

beforeEach(() => {
  writes = [];
  saveCalls = [];
  getPrefs = async () => ({ enabled: true, detectGame: true, detectMusic: true });
  savePrefs = async (prefs) => prefs;
  getStatus = async () => ({
    detectedGame: null,
    detectedMusic: null,
    kookPublished: null,
    oopzPublished: null,
  });
  getRunning = async () => [];
  getCustom = async () => [];
  saveCustom = async () => [];
  hideCustom = async () => [];
  deleteCustom = async () => [];
});

test("初始化迟到响应不会覆盖用户已做的开关切换", async () => {
  let finishLoad!: (p: ActivityPrefs) => void;
  getPrefs = () => new Promise((resolve) => { finishLoad = resolve; });
  const store = await load();

  const loading = store.loadActivityPrefs();
  await flush();
  await store.updateActivityPrefs({ enabled: false });
  finishLoad({ enabled: true, detectGame: true, detectMusic: true });
  await loading;

  expect(store.activityPrefs()).toEqual({ enabled: false, detectGame: true, detectMusic: true });
  expect(writes).toEqual([{ enabled: false, detectGame: true, detectMusic: true }]);
});

test("连续快速点击按顺序串行落盘且不吞点击", async () => {
  const store = await load();
  await store.loadActivityPrefs();

  let finishFirst!: (p: ActivityPrefs) => void;
  let firstCall = true;
  savePrefs = (prefs) => {
    if (firstCall) {
      firstCall = false;
      return new Promise((resolve) => { finishFirst = resolve; });
    }
    return Promise.resolve(prefs);
  };

  const first = store.updateActivityPrefs({ detectGame: false });
  const second = store.updateActivityPrefs({ detectMusic: false });
  await flush();
  expect(writes).toEqual([{ enabled: true, detectGame: false, detectMusic: true }]);
  expect(store.activitySaving()).toBe(true);
  expect(store.activityPrefs()).toEqual({ enabled: true, detectGame: false, detectMusic: false });

  finishFirst({ enabled: true, detectGame: false, detectMusic: true });
  await Promise.all([first, second]);

  expect(writes).toEqual([
    { enabled: true, detectGame: false, detectMusic: true },
    { enabled: true, detectGame: false, detectMusic: false },
  ]);
  expect(store.activityPrefs()).toEqual({ enabled: true, detectGame: false, detectMusic: false });
  expect(store.activitySaving()).toBe(false);
});

test("保存失败回滚到上一次已确认值并设置错误提示", async () => {
  const store = await load();
  await store.loadActivityPrefs();
  await store.updateActivityPrefs({ detectGame: false });

  savePrefs = async () => { throw new Error("数据目录不可用"); };
  await store.updateActivityPrefs({ detectMusic: false });

  expect(store.activityPrefs()).toEqual({ enabled: true, detectGame: false, detectMusic: true });
  expect(store.activityError()).toBe("数据目录不可用");
  expect(store.activitySaving()).toBe(false);
});

test("状态轮询丢弃乱序迟到的旧响应", async () => {
  const store = await load();
  const resolvers: Array<(s: ActivityStatus) => void> = [];
  getStatus = () => new Promise((resolve) => { resolvers.push(resolve); });

  const oldReq = store.loadActivityStatus();
  const newReq = store.loadActivityStatus();
  await flush();

  resolvers[1]({
    detectedGame: "英雄联盟",
    detectedMusic: null,
    kookPublished: "正在玩 英雄联盟",
    oopzPublished: "正在玩 英雄联盟",
  });
  await newReq;
  resolvers[0]({
    detectedGame: "旧游戏",
    detectedMusic: "旧歌",
    kookPublished: "正在玩 旧游戏",
    oopzPublished: null,
  });
  await oldReq;

  expect(store.activityStatus()).toEqual({
    detectedGame: "英雄联盟",
    detectedMusic: null,
    kookPublished: "正在玩 英雄联盟",
    oopzPublished: "正在玩 英雄联盟",
  });
});

test("clearActivityStatus 按平台分流：kook 保留本地写回与 401 错误、oopz 不中断写、无参全量中断", async () => {
  const store = await load();
  const localItem: CustomActivityItem = {
    processName: "code",
    displayName: "本地规则",
    hidden: false,
    updatedAt: 200,
    running: true,
    active: true,
    kookId: 10,
    local: true,
  };
  const cloudOnly: CustomActivityItem = {
    processName: "cloudonly",
    displayName: "纯云端",
    hidden: false,
    updatedAt: 100,
    running: false,
    active: false,
    kookId: 20,
    local: false,
  };
  getCustom = async () => [localItem, cloudOnly];
  await store.loadCustomGames();
  getStatus = async () => ({
    detectedGame: "英雄联盟",
    detectedMusic: "晴天 - 周杰伦",
    kookPublished: "正在玩 英雄联盟",
    oopzPublished: "正在玩 英雄联盟",
  });
  await store.loadActivityStatus();

  let resolveStaleStatus!: (s: ActivityStatus) => void;
  getStatus = () => new Promise((resolve) => { resolveStaleStatus = resolve; });
  let resolveBlockedSave!: (items: CustomActivityItem[]) => void;
  saveCustom = () => new Promise((resolve) => { resolveBlockedSave = resolve; });
  const inFlightStatus = store.loadActivityStatus();
  const blockedSave = store.saveCustomGame("code", "离线本地改名", true);
  await flush();
  expect(store.customBusy()).toBe(true);

  store.clearActivityStatus("kook");
  expect(store.customBusy()).toBe(true);
  expect(store.customLoading()).toBe(false);
  expect(store.activityStatus()).toEqual({
    detectedGame: "英雄联盟",
    detectedMusic: "晴天 - 周杰伦",
    kookPublished: null,
    oopzPublished: "正在玩 英雄联盟",
  });
  expect(store.customGames()).toEqual([{ ...localItem, kookId: null }]);

  let resolveConcurrentLoad!: (items: CustomActivityItem[]) => void;
  getCustom = () => new Promise((resolve) => { resolveConcurrentLoad = resolve; });
  const expireReload = store.loadCustomGames();
  await flush();
  expect(store.customLoading()).toBe(true);

  resolveStaleStatus({
    detectedGame: "旧游戏",
    detectedMusic: "旧歌",
    kookPublished: "正在玩 旧游戏",
    oopzPublished: "正在玩 旧游戏",
  });
  resolveBlockedSave([
    { ...localItem, displayName: "离线本地改名", kookId: 10 },
    { ...cloudOnly },
  ]);
  expect(await blockedSave).toBe(true);
  await inFlightStatus;
  expect(store.customBusy()).toBe(false);
  expect(store.customLoading()).toBe(false);
  expect(store.activityStatus().kookPublished).toBeNull();
  expect(store.activityStatus().oopzPublished).toBe("正在玩 英雄联盟");
  expect(store.customGames()).toEqual([
    { ...localItem, displayName: "离线本地改名", kookId: null },
  ]);

  resolveConcurrentLoad([{ ...localItem, displayName: "迟到读响应" }]);
  await expireReload;
  expect(store.customGames()).toEqual([
    { ...localItem, displayName: "离线本地改名", kookId: null },
  ]);

  let reject401!: (err: Error) => void;
  saveCustom = () => new Promise((_res, rej) => { reject401 = rej; });
  const first401 = store.saveCustomGame("code", "触发401", false);
  await flush();
  store.clearActivityStatus("kook");
  reject401(new Error("登录已失效"));
  expect(await first401).toBe(false);
  expect(store.customError()).toBe("登录已失效");
  expect(store.customBusy()).toBe(false);

  let resolveOopzSave!: (items: CustomActivityItem[]) => void;
  saveCustom = () => new Promise((resolve) => { resolveOopzSave = resolve; });
  const saveDuringOopzClear = store.saveCustomGame("code", "KOOK保留", false);
  await flush();
  store.clearActivityStatus("oopz");
  expect(store.customBusy()).toBe(true);
  expect(store.activityStatus().oopzPublished).toBeNull();
  resolveOopzSave([{ ...localItem, displayName: "KOOK保留", kookId: 10 }, { ...cloudOnly }]);
  expect(await saveDuringOopzClear).toBe(true);
  expect(store.customGames()).toEqual([
    { ...localItem, displayName: "KOOK保留", kookId: 10 },
    { ...cloudOnly },
  ]);

  let resolveAbortedSave!: (items: CustomActivityItem[]) => void;
  saveCustom = () => new Promise((resolve) => { resolveAbortedSave = resolve; });
  let rejectStaleRunning!: (err: Error) => void;
  getRunning = () => new Promise((_res, rej) => { rejectStaleRunning = rej; });
  const abortedSave = store.saveCustomGame("code", "应被全量中断", false);
  const inFlightRun = store.loadRunningProcesses();
  await flush();
  expect(store.customBusy()).toBe(true);
  expect(store.runningLoading()).toBe(true);

  store.clearActivityStatus();
  expect(store.customBusy()).toBe(false);
  expect(store.runningLoading()).toBe(false);
  expect(store.activityStatus()).toEqual(store.DEFAULT_ACTIVITY_STATUS);
  expect(store.customGames()).toEqual([]);

  resolveAbortedSave([{ ...localItem, displayName: "不应落盘" }]);
  rejectStaleRunning(new Error("扫描失败"));
  expect(await abortedSave).toBe(false);
  expect(await inFlightRun).toBeNull();
  expect(store.customGames()).toEqual([]);
  expect(store.customError()).toBeNull();
});

test("自定义正在玩 reconcile 保持条目引用稳定并同步复位并发 loading 与透传 preserveHidden", async () => {
  const store = await load();
  const sample: CustomActivityItem = {
    processName: "code",
    displayName: "写代码",
    hidden: false,
    updatedAt: 100,
    running: true,
    active: true,
    kookId: 42,
    local: true,
  };

  getCustom = async () => [{ ...sample }];
  await store.loadCustomGames();
  const listRefBefore = store.customGames();

  getCustom = async () => [{ ...sample, active: false }];
  await store.loadCustomGames();
  expect(store.customGames()).toBe(listRefBefore);
  expect(store.customGames()[0]?.active).toBe(false);
  const storeSrc = readFileSync(fileURLToPath(new URL("../activity.ts", import.meta.url)), "utf8");
  expect(storeSrc).toContain('reconcile(next, { key: "processName" })');

  let finishOldLoad!: (items: CustomActivityItem[]) => void;
  getCustom = () => new Promise((resolve) => { finishOldLoad = resolve; });
  saveCustom = async (_p, name, preserveHidden) => [
    { ...sample, displayName: name, hidden: Boolean(preserveHidden) },
  ];
  hideCustom = async (_p, hidden) => [{ ...sample, hidden }];
  deleteCustom = async () => [];

  const oldLoad = store.loadCustomGames();
  await flush();
  expect(store.customLoading()).toBe(true);

  const saved = await store.saveCustomGame("code", "新名字", true);
  expect(saved).toBe(true);
  expect(store.customLoading()).toBe(false);
  expect(saveCalls[0]).toEqual({
    processName: "code",
    displayName: "新名字",
    preserveHidden: true,
  });
  expect(store.customGames()).toEqual([{ ...sample, displayName: "新名字", hidden: true }]);

  finishOldLoad([sample]);
  await oldLoad;
  expect(store.customGames()).toEqual([{ ...sample, displayName: "新名字", hidden: true }]);

  const hiddenOk = await store.setCustomGameHidden("code", true);
  expect(hiddenOk).toBe(true);
  expect(store.customGames()[0]?.hidden).toBe(true);

  const delOk = await store.deleteCustomGame("code");
  expect(delOk).toBe(true);
  expect(store.customGames()).toEqual([]);

  saveCustom = async () => { throw new Error("显示名称不能为空"); };
  const failSave = await store.saveCustomGame("code", "   ");
  expect(failSave).toBe(false);
  expect(store.customError()).toBe("显示名称不能为空");
  expect(saveCalls[1]?.preserveHidden).toBe(false);
});

test("运行中进程加载支持取消、丢弃旧响应且选项文案规范", async () => {
  const store = await load();
  const resolvers: Array<(items: RunningAppCandidate[]) => void> = [];
  const rejecters: Array<(err: Error) => void> = [];
  getRunning = () => new Promise((resolve, reject) => {
    resolvers.push(resolve);
    rejecters.push(reject);
  });

  const first = store.loadRunningProcesses();
  const second = store.loadRunningProcesses();
  await flush();

  const fresh: RunningAppCandidate[] = [
    {
      processName: "code",
      exeName: "Code.exe",
      suggestedName: "Visual Studio Code",
      windowTitle: "cdapp",
    },
    {
      processName: "demo",
      exeName: "demo.exe",
      suggestedName: "demo",
      windowTitle: "Demo",
    },
  ];
  resolvers[1](fresh);
  expect(await second).toEqual(fresh);

  resolvers[0]([
    {
      processName: "stale",
      exeName: "stale.exe",
      suggestedName: "Stale",
      windowTitle: "Stale",
    },
  ]);
  expect(await first).toBeNull();
  expect(store.runningProcesses()).toEqual(fresh);
  expect(store.formatCandidateLabel(fresh[0]!)).toBe("Visual Studio Code - Code.exe");
  expect(store.formatCandidateLabel(fresh[1]!)).toBe("demo.exe");

  const canceled = store.loadRunningProcesses();
  await flush();
  expect(store.runningLoading()).toBe(true);
  store.cancelRunningProcessesLoad();
  expect(store.runningLoading()).toBe(false);
  rejecters[2](new Error("弹窗关闭后扫描失败"));
  expect(await canceled).toBeNull();
  expect(store.customError()).toBeNull();
});

test("总开关或子开关关闭时展示已关闭且活动设置文案合规", async () => {
  const store = await load();
  const emptyStatus: ActivityStatus = {
    detectedGame: null,
    detectedMusic: null,
    kookPublished: null,
    oopzPublished: null,
  };
  const activeStatus: ActivityStatus = {
    detectedGame: "英雄联盟",
    detectedMusic: "晴天 - 周杰伦",
    kookPublished: "正在玩 英雄联盟",
    oopzPublished: "正在玩 英雄联盟",
  };

  const disabledAll = { enabled: false, detectGame: true, detectMusic: true };
  expect(store.isActivityPaused(disabledAll)).toBe(true);
  expect(store.gameStatusText(disabledAll, activeStatus)).toBe("已关闭");
  expect(store.musicStatusText(disabledAll, activeStatus)).toBe("已关闭");

  const bothSubOff = { enabled: true, detectGame: false, detectMusic: false };
  expect(store.isActivityPaused(bothSubOff)).toBe(true);
  expect(store.gameStatusText(bothSubOff, emptyStatus)).toBe("已关闭");
  expect(store.musicStatusText(bothSubOff, emptyStatus)).toBe("已关闭");

  const gameOffOnly = { enabled: true, detectGame: false, detectMusic: true };
  expect(store.isActivityPaused(gameOffOnly)).toBe(false);
  expect(store.gameStatusText(gameOffOnly, activeStatus)).toBe("已关闭");
  expect(store.musicStatusText(gameOffOnly, activeStatus)).toBe("晴天 - 周杰伦");

  const allOn = { enabled: true, detectGame: true, detectMusic: true };
  expect(store.gameStatusText(allOn, emptyStatus)).toBe("无");
  expect(store.musicStatusText(allOn, emptyStatus)).toBe("无");
  expect(store.gameStatusText(allOn, activeStatus)).toBe("英雄联盟");
  expect(store.musicStatusText(allOn, activeStatus)).toBe("晴天 - 周杰伦");

  const forbidden = /[，,()（）·;；你]/;
  for (const text of Object.values(store.ACTIVITY_COPY)) {
    expect(forbidden.test(text)).toBe(false);
  }
  for (const text of Object.values(store.CUSTOM_ACTIVITY_COPY)) {
    expect(forbidden.test(text)).toBe(false);
  }
  for (const rel of [
    "../../components/settings/ActivitySettings.tsx",
    "../../components/settings/ActivityCustomSection.tsx",
  ]) {
    const filePath = fileURLToPath(new URL(rel, import.meta.url));
    const src = readFileSync(filePath, "utf8");
    expect(src.includes("·")).toBe(false);
    expect(src.includes("你")).toBe(false);
    expect(src.includes("kookPublished")).toBe(false);
    expect(src.includes("oopzPublished")).toBe(false);
  }
});
