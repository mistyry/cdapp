import { createSignal } from "solid-js";
import { createStore, reconcile } from "solid-js/store";
import {
  api,
  errorText,
  type ActivityPrefs,
  type ActivityStatus,
  type CustomActivityItem,
  type RunningAppCandidate,
} from "../lib/api";

export const DEFAULT_ACTIVITY_PREFS: ActivityPrefs = {
  enabled: true,
  detectGame: true,
  detectMusic: true,
};

export const DEFAULT_ACTIVITY_STATUS: ActivityStatus = {
  detectedGame: null,
  detectedMusic: null,
  kookPublished: null,
  oopzPublished: null,
};

export const ACTIVITY_COPY = {
  reportSection: "动态",
  enabledLabel: "分享动态",
  gameLabel: "正在玩",
  musicLabel: "正在听",
  statusSection: "当前动态",
  currentGameLabel: "当前正在玩",
  currentMusicLabel: "当前正在听",
  pausedText: "已关闭",
  emptyText: "无",
} as const;

export const CUSTOM_ACTIVITY_COPY = {
  sectionTitle: "自定义正在玩",
  addRowLabel: "自定义进程",
  addButton: "添加进程",
  modalTitle: "添加自定义正在玩",
  processLabel: "运行中进程",
  refreshTip: "刷新进程列表",
  emptyProcesses: "未检测到运行中进程",
  loadingProcesses: "正在检测进程",
  nameLabel: "显示名称",
  namePlaceholder: "输入显示名称",
  cancel: "取消",
  save: "保存",
  renameTip: "重命名",
  hideTip: "隐藏",
  showTip: "显示",
  deleteTip: "删除",
  saveRenameTip: "保存名称",
  cancelRenameTip: "取消重命名",
  hiddenTag: "已隐藏",
  activeTag: "上报中",
  runningTag: "运行中",
} as const;

export const [activityPrefs, setActivityPrefsSignal] = createSignal<ActivityPrefs>(DEFAULT_ACTIVITY_PREFS);
export const [activityStatus, setActivityStatusSignal] = createSignal<ActivityStatus>(DEFAULT_ACTIVITY_STATUS);
export const [activitySaving, setActivitySaving] = createSignal(false);
export const [activityError, setActivityError] = createSignal<string | null>(null);

const [customState, setCustomState] = createStore<{ items: CustomActivityItem[] }>({ items: [] });
export const customGames = (): CustomActivityItem[] => customState.items;
export const [runningProcesses, setRunningProcesses] = createSignal<RunningAppCandidate[]>([]);
export const [customLoading, setCustomLoading] = createSignal(false);
export const [runningLoading, setRunningLoading] = createSignal(false);
export const [customBusy, setCustomBusy] = createSignal(false);
export const [customError, setCustomError] = createSignal<string | null>(null);

let confirmed: ActivityPrefs = DEFAULT_ACTIVITY_PREFS;
let desired: ActivityPrefs = DEFAULT_ACTIVITY_PREFS;
let prefsVersion = 0;
let loadSeq = 0;
let writeSeq = 0;
let statusSeq = 0;
let customListSeq = 0;
let customMutSeq = 0;
let kookClearedSeq = 0;
let runningProcSeq = 0;
let writes = Promise.resolve();

function applyCustomGames(next: CustomActivityItem[]): void {
  setCustomState("items", reconcile(next, { key: "processName" }));
}

function stripKookCloud(items: readonly CustomActivityItem[]): CustomActivityItem[] {
  return items
    .filter((item) => item.local)
    .map((item) => ({
      processName: item.processName,
      displayName: item.displayName,
      hidden: item.hidden,
      updatedAt: item.updatedAt,
      running: item.running,
      active: item.active,
      kookId: null,
      local: true,
    }));
}

export function isActivityPaused(prefs: ActivityPrefs): boolean {
  return !prefs.enabled || (!prefs.detectGame && !prefs.detectMusic);
}

export function gameStatusText(prefs: ActivityPrefs, status: ActivityStatus): string {
  if (!prefs.enabled || !prefs.detectGame) return ACTIVITY_COPY.pausedText;
  return status.detectedGame || ACTIVITY_COPY.emptyText;
}

export function musicStatusText(prefs: ActivityPrefs, status: ActivityStatus): string {
  if (!prefs.enabled || !prefs.detectMusic) return ACTIVITY_COPY.pausedText;
  return status.detectedMusic || ACTIVITY_COPY.emptyText;
}

export function formatCandidateLabel(candidate: RunningAppCandidate): string {
  const name = candidate.suggestedName.trim();
  const exe = candidate.exeName.trim();
  if (!name) return exe || candidate.processName;
  if (!exe) return name;
  const lowName = name.toLowerCase();
  if (lowName === exe.toLowerCase() || lowName === candidate.processName.toLowerCase()) {
    return exe;
  }
  return `${name} - ${exe}`;
}

export function clearCustomError(): void {
  setCustomError(null);
}

export function cancelRunningProcessesLoad(): void {
  runningProcSeq++;
  setRunningLoading(false);
}

export async function loadActivityPrefs(): Promise<void> {
  const mine = ++loadSeq;
  const startedVersion = prefsVersion;
  try {
    const next = await api.activityPrefs();
    if (mine !== loadSeq || startedVersion !== prefsVersion) return;
    confirmed = next;
    desired = next;
    setActivityPrefsSignal(next);
    setActivityError(null);
  } catch (e) {
    if (mine !== loadSeq || startedVersion !== prefsVersion) return;
    setActivityError(errorText(e));
  }
}

export function updateActivityPrefs(patch: Partial<ActivityPrefs>): Promise<void> {
  const mine = ++writeSeq;
  prefsVersion++;
  desired = { ...desired, ...patch };
  const next: ActivityPrefs = { ...desired };
  setActivityPrefsSignal(next);
  setActivityError(null);
  setActivitySaving(true);

  const pending = writes.then(async () => {
    try {
      const saved = await api.setActivityPrefs(next);
      confirmed = saved;
      if (mine === writeSeq) {
        desired = saved;
        setActivityPrefsSignal(saved);
      }
    } catch (e) {
      if (mine === writeSeq) {
        desired = confirmed;
        setActivityPrefsSignal(confirmed);
        setActivityError(errorText(e));
      }
    } finally {
      if (mine === writeSeq) setActivitySaving(false);
    }
  });
  writes = pending.catch(() => {});
  return writes;
}

export function clearActivityStatus(platform?: "kook" | "oopz"): void {
  if (!platform) {
    statusSeq++;
    customListSeq++;
    customMutSeq++;
    runningProcSeq++;
    setCustomLoading(false);
    setCustomBusy(false);
    setRunningLoading(false);
    setCustomError(null);
    setActivityStatusSignal({ ...DEFAULT_ACTIVITY_STATUS });
    applyCustomGames([]);
    setRunningProcesses([]);
    return;
  }
  if (platform === "oopz") {
    statusSeq++;
    setActivityStatusSignal((cur) => ({ ...cur, oopzPublished: null }));
    return;
  }
  statusSeq++;
  customListSeq++;
  kookClearedSeq++;
  setCustomLoading(false);
  applyCustomGames(stripKookCloud(customState.items));
  setActivityStatusSignal((cur) => ({ ...cur, kookPublished: null }));
}

export async function loadActivityStatus(): Promise<void> {
  const mine = ++statusSeq;
  try {
    const next = await api.activityStatus();
    if (mine !== statusSeq) return;
    setActivityStatusSignal(next);
  } catch {
    return;
  }
}

export async function loadCustomGames(): Promise<void> {
  const mine = ++customListSeq;
  const startedMut = customMutSeq;
  setCustomLoading(true);
  try {
    const next = await api.activityCustomGames();
    if (mine !== customListSeq || startedMut !== customMutSeq) return;
    applyCustomGames(next);
  } catch (e) {
    if (mine !== customListSeq || startedMut !== customMutSeq) return;
    setCustomError(errorText(e));
  } finally {
    if (mine === customListSeq) setCustomLoading(false);
  }
}

export async function loadRunningProcesses(): Promise<RunningAppCandidate[] | null> {
  const mine = ++runningProcSeq;
  setRunningLoading(true);
  try {
    const next = await api.activityRunningProcesses();
    if (mine !== runningProcSeq) return null;
    setRunningProcesses(next);
    return next;
  } catch (e) {
    if (mine !== runningProcSeq) return null;
    setCustomError(errorText(e));
    return null;
  } finally {
    if (mine === runningProcSeq) setRunningLoading(false);
  }
}

export async function saveCustomGame(
  processName: string,
  displayName: string,
  preserveHidden = false,
): Promise<boolean> {
  const mine = ++customMutSeq;
  const startedKookCleared = kookClearedSeq;
  customListSeq++;
  setCustomLoading(false);
  setCustomBusy(true);
  setCustomError(null);
  try {
    const next = await api.activitySaveCustomGame(processName, displayName, preserveHidden);
    if (mine !== customMutSeq) return false;
    customListSeq++;
    setCustomLoading(false);
    applyCustomGames(startedKookCleared === kookClearedSeq ? next : stripKookCloud(next));
    return true;
  } catch (e) {
    if (mine === customMutSeq) setCustomError(errorText(e));
    return false;
  } finally {
    if (mine === customMutSeq) setCustomBusy(false);
  }
}

export async function setCustomGameHidden(processName: string, hidden: boolean): Promise<boolean> {
  const mine = ++customMutSeq;
  const startedKookCleared = kookClearedSeq;
  customListSeq++;
  setCustomLoading(false);
  setCustomBusy(true);
  setCustomError(null);
  try {
    const next = await api.activitySetCustomGameHidden(processName, hidden);
    if (mine !== customMutSeq) return false;
    customListSeq++;
    setCustomLoading(false);
    applyCustomGames(startedKookCleared === kookClearedSeq ? next : stripKookCloud(next));
    return true;
  } catch (e) {
    if (mine === customMutSeq) setCustomError(errorText(e));
    return false;
  } finally {
    if (mine === customMutSeq) setCustomBusy(false);
  }
}

export async function deleteCustomGame(processName: string): Promise<boolean> {
  const mine = ++customMutSeq;
  const startedKookCleared = kookClearedSeq;
  customListSeq++;
  setCustomLoading(false);
  setCustomBusy(true);
  setCustomError(null);
  try {
    const next = await api.activityDeleteCustomGame(processName);
    if (mine !== customMutSeq) return false;
    customListSeq++;
    setCustomLoading(false);
    applyCustomGames(startedKookCleared === kookClearedSeq ? next : stripKookCloud(next));
    return true;
  } catch (e) {
    if (mine === customMutSeq) setCustomError(errorText(e));
    return false;
  } finally {
    if (mine === customMutSeq) setCustomBusy(false);
  }
}
