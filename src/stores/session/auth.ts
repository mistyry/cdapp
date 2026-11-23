import { api, errorText, setUnauthorizedHandler, type OopzProfile, type Raw } from "../../lib/api";
import { forgetAccountCache } from "../../lib/accountState";
import { clearKookFallback, loadPeerVolumes, resetVoice } from "../voice";
import { loadShareAudio, resetShareAudio } from "../share";
import { loadStageCollapsed, resetUi, setUi, ui } from "../ui";
import { resetAccess } from "./access";
import { remember, toUser } from "./convert";
import { loadDms, resetDm } from "./dm";
import { resetEdit } from "./edit";
import { resetGateway, startGateway, stopListeners } from "./gateway";
import { resetHistory } from "./history";
import { dropSubscription } from "./members";
import { loadGuilds, resetNav } from "./nav";
import { resetOutbox } from "./outbox";
import { DM_LIST0, report, session, setSession, st } from "./state";
import { resetUnread, syncUnread } from "./unread";

let kookEnteredAccount = -1;
let pendingKookRaw: Raw | null = null;
let kookLoginPending: Promise<boolean> | null = null;
let workspacePending: Promise<void> | null = null;

function expiredNotice(message: string, prefix = "登录已失效") {
  const trimmed = message.trim().replace(/^(?:KOOK\s*)?登录已失效[：:]\s*/, "");
  if (!trimmed || trimmed === "登录已失效" || trimmed === prefix) return prefix;
  return `${prefix}：${trimmed}`;
}

export async function boot() {
  reset("boot");
  const gen = st.account;
  const [kookRes, oopzRes] = await Promise.allSettled([
    api.restoreSession(),
    api.oopzRestoreSession(),
  ]);
  if (gen !== st.account) return;

  const kook = kookRes.status === "fulfilled" ? (kookRes.value ?? { status: "none" as const }) : null;
  const oopz = oopzRes.status === "fulfilled" ? (oopzRes.value ?? { status: "none" as const }) : null;

  const oopzNotice = oopz?.status === "expired"
    ? expiredNotice(oopz.message)
    : oopzRes.status === "rejected"
      ? errorText(oopzRes.reason)
      : null;
  const kookNotice = kook?.status === "expired"
    ? expiredNotice(kook.message)
    : kookRes.status === "rejected"
      ? errorText(kookRes.reason)
      : null;

  if (oopz?.status === "ready") {
    setSession({ oopz: oopz.me, oopzNotice: null });
  } else if (oopzNotice) {
    setSession("oopzNotice", oopzNotice);
  }

  if (kook?.status === "ready") {
    const enteredGen = st.account + 1;
    await enter(kook.me);
    if (st.account === enteredGen && session.phase === "ready" && oopzRes.status === "rejected") {
      setSession("error", `OOPZ 登录恢复失败：${errorText(oopzRes.reason)}`);
    }
    return;
  }

  if (oopz?.status === "ready") {
    setSession({
      phase: "ready",
      notice: kookNotice,
      error: kookRes.status === "rejected" ? `KOOK 登录恢复失败：${errorText(kookRes.reason)}` : null,
      loginTarget: null,
    });
    return;
  }

  if (kookRes.status === "rejected" || oopzRes.status === "rejected") {
    const firstErr = kookRes.status === "rejected" ? kookRes.reason : (oopzRes as PromiseRejectedResult).reason;
    setSession({ phase: "restore_failed", error: errorText(firstErr) });
    return;
  }

  setSession({ phase: "login", notice: kookNotice });
}

export async function enter(meRaw?: Raw) {
  const gen = ++st.account;
  pendingKookRaw = null;
  try {
    const me = toUser(meRaw ?? (await api.me()));
    if (gen !== st.account) return;
    me.online = true;
    remember(me);
    kookEnteredAccount = gen;
    clearKookFallback();
    setSession({ me, phase: "ready", notice: null, error: null, loginTarget: null });
    void loadPeerVolumes(me.id);
    void loadShareAudio(me.id);
    void loadStageCollapsed(me.id);
    await startGateway(gen);
  } catch (e) {
    if (gen !== st.account) return;
    if (session.phase !== "ready") {
      setSession({ phase: "login", notice: `登录失败：${errorText(e)}` });
      return;
    }
    report(e);
  }
  if (gen === st.account) await Promise.all([loadGuilds(), syncUnread(), loadDms()]);
}

export async function loginKookComplete(meRaw?: Raw): Promise<boolean> {
  const gen = st.account;
  const task = (async () => {
    try {
      const raw = meRaw ?? (await api.me());
      if (gen !== st.account) return false;
      const me = toUser(raw);
      me.online = true;
      remember(me);
      pendingKookRaw = raw;
      clearKookFallback();
      setSession({ me, notice: null, error: null });
      return true;
    } catch (e) {
      if (gen !== st.account) return false;
      setSession("notice", `登录失败：${errorText(e)}`);
      return false;
    }
  })();
  kookLoginPending = task;
  try {
    return await task;
  } finally {
    if (kookLoginPending === task) kookLoginPending = null;
  }
}

export function setOopzSession(profile: OopzProfile) {
  setSession({ oopz: profile, oopzNotice: null, error: null });
}

export async function enterWorkspace() {
  if (workspacePending) return workspacePending;
  const gen = st.account;
  const task = (async () => {
    if (kookLoginPending) await kookLoginPending.catch(() => false);
    if (gen !== st.account) return;
    if (!session.me && !session.oopz) return;
    if (session.me && kookEnteredAccount !== st.account) {
      await enter(pendingKookRaw ?? undefined);
      return;
    }
    setSession({ phase: "ready", error: null, loginTarget: null });
  })();
  workspacePending = task;
  try {
    await task;
  } finally {
    if (workspacePending === task) workspacePending = null;
  }
}

export function openPlatformLogin(target: "kook" | "oopz") {
  setUi("settings", null);
  setSession({ phase: "login", loginTarget: target });
}

function resetKook(phase: "login" | "boot" | "ready", notice: string | null = null, keepSettings = false) {
  st.epoch++;
  st.account++;
  kookEnteredAccount = -1;
  pendingKookRaw = null;
  kookLoginPending = null;
  workspacePending = null;
  forgetAccountCache();
  resetHistory();
  resetAccess();
  resetNav();
  dropSubscription();
  stopListeners();
  resetOutbox();
  setSession({
    phase,
    notice,
    loadFailed: false,
    me: null,
    users: {},
    guilds: [],
    folders: null,
    foldersFailed: false,
    messages: {},
    history: {},
    outbox: {},
    unread: {},
    access: {},
    members: null,
    gateway: "offline",
    gatewayInfo: null,
    recovery: null,
    error: null,
    refs: { roles: {}, channels: {} },
    focus: null,
    dms: [],
    dmList: { ...DM_LIST0 },
    dmByUser: {},
  });
  resetDm();
  resetUnread();
  resetGateway();
  resetEdit();
  resetUi(keepSettings);
  resetVoice();
  resetShareAudio();
}

export function reset(phase: "login" | "boot", notice: string | null = null) {
  resetKook(phase, notice);
  setSession({ oopz: null, oopzNotice: null, loginTarget: null });
}

export async function logoutKook() {
  const stayReady = session.phase === "ready" && session.oopz !== null;
  const keepSettings = stayReady && ui.settings !== null;
  resetKook(stayReady ? "ready" : "login", null, keepSettings);
  await api.logout().catch(report);
}

export async function logoutOopz() {
  const stayReady = session.phase === "ready" && session.me !== null;
  setSession({ oopz: null, oopzNotice: null });
  if (session.phase === "ready" && !stayReady) {
    st.account++;
    resetUi();
    resetVoice();
    resetShareAudio();
    setSession({ phase: "login", loginTarget: null });
  }
  await api.oopzLogout().catch(report);
}

export async function logout() {
  const hadOopz = session.oopz !== null;
  reset("login");
  await Promise.all([
    api.logout().catch(report),
    hadOopz ? api.oopzLogout().catch(report) : Promise.resolve(),
  ]);
}

export async function logoutAll() {
  reset("login");
  await Promise.all([
    api.logout().catch(report),
    api.oopzLogout().catch(report),
  ]);
}

export function expire(message: string, gen = st.account) {
  if (gen !== st.account || (session.phase !== "ready" && session.phase !== "login") || !session.me) return;
  if (session.phase === "login") {
    resetKook("login", expiredNotice(message));
    setSession("error", expiredNotice(message, "KOOK 登录已失效"));
    api.voiceLeave().catch(() => {});
    return;
  }
  if (!session.oopz) {
    reset("login", expiredNotice(message));
    api.voiceLeave().catch(() => {});
    return;
  }
  const keepSettings = ui.settings !== null;
  resetKook("ready", expiredNotice(message), keepSettings);
  setSession("error", expiredNotice(message, "KOOK 登录已失效"));
  api.voiceLeave().catch(() => {});
}
setUnauthorizedHandler(expire, () => st.account);

export function skipRestore() {
  reset("login");
}
