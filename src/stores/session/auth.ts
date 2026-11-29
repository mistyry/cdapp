import { produce } from "solid-js/store";
import { api, errorText, setOopzUnauthorizedHandler, setUnauthorizedHandler, type OopzProfile, type Raw } from "../../lib/api";
import { forgetAccountCache } from "../../lib/accountState";
import { clearActivityStatus, loadCustomGames } from "../activity";
import { clearAgoraFallback, loadPeerVolumes, resetVoice, voice } from "../voice";
import { loadShareAudio, resetShareAudio } from "../share";
import { DM_VIEW, loadStageCollapsed, NONE, resetUi, setUi, ui } from "../ui";
import { closeViewer, pauseActiveAudio } from "../mediaViewer";
import { closeUserCard, resetUserCard } from "../userCard";
import { resetAccess } from "./access";
import { remember, toUser } from "./convert";
import { dmOf, loadDms, resetDm } from "./dm";
import { resetEdit } from "./edit";
import { loadOpenFolders, loadRailOrder, resetFolderState } from "./folders";
import { resetGateway, resetPlatformGateway, startGateway, stopListeners } from "./gateway";
import { resetHistory } from "./history";
import { closeMembers, dropSubscription } from "./members";
import { loadGuilds, loadOopzGuilds, resetNav, selectGuild, syncActivePlatform } from "./nav";
import { resetOutbox } from "./outbox";
import { DM_LIST0, dmKey, emptyGateways, report, session, setSession, st } from "./state";
import { loadUnread, resetUnread, syncUnread } from "./unread";

let kookEnteredAccount = -1;
let oopzEnteredAccount = -1;
let pendingKookRaw: Raw | null = null;
let kookLoginPending: Promise<boolean> | null = null;
let workspacePending: Promise<void> | null = null;

function rememberOopz(profile: OopzProfile) {
  remember({
    id: profile.uid,
    name: profile.name || profile.uid,
    tag: profile.pid || undefined,
    avatar: profile.avatar || undefined,
    online: true,
    pid: profile.pid || undefined,
  });
}

function keepRecords<T>(src: Record<string, T>, keep: Set<string>): Record<string, T> {
  const out: Record<string, T> = {};
  for (const [k, v] of Object.entries(src)) if (keep.has(k)) out[k] = v;
  return out;
}

function dropRecords<T>(src: Record<string, T>, drop: Set<string>): Record<string, T> {
  const out: Record<string, T> = {};
  for (const [k, v] of Object.entries(src)) if (!drop.has(k)) out[k] = v;
  return out;
}

async function enterOopz(prefsOwner = false) {
  const profile = session.oopz;
  const gen = st.oopzAccount;
  if (!profile) return;
  const needGateway = oopzEnteredAccount !== gen;
  oopzEnteredAccount = gen;
  clearAgoraFallback();
  rememberOopz(profile);
  void loadOpenFolders("oopz", profile.uid);
  if (session.me) void loadRailOrder();
  if (prefsOwner) {
    syncActivePlatform("oopz");
    void loadPeerVolumes(profile.uid);
    void loadShareAudio(profile.uid);
    void loadStageCollapsed(profile.uid);
  }
  if (needGateway) {
    try {
      await startGateway(gen, "oopz");
    } catch (e) {
      if (gen === st.oopzAccount && !session.me) report(e);
    }
    if (gen !== st.oopzAccount) return;
  }
  await loadOopzGuilds();
  if (gen !== st.oopzAccount) return;
  await loadDms();
}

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
    rememberOopz(oopz.me);
  } else if (oopzNotice) {
    setSession("oopzNotice", oopzNotice);
  }

  if (kook?.status === "ready") {
    const enteredGen = st.account + 1;
    await enter(kook.me);
    if (st.account === enteredGen && session.phase === "ready") {
      if (oopzRes.status === "rejected") setSession("error", `OOPZ 登录恢复失败：${errorText(oopzRes.reason)}`);
      else if (oopz?.status === "ready" && session.oopz?.uid === oopz.me.uid) void enterOopz(false);
    }
    return;
  }

  if (oopz?.status === "ready") {
    const kookErr = kookRes.status === "rejected" ? `KOOK 登录恢复失败：${errorText(kookRes.reason)}` : null;
    setSession({
      phase: "ready",
      notice: kookNotice,
      error: kookErr,
      loginTarget: null,
    });
    await enterOopz(true);
    if (kookErr && !session.error) setSession("error", kookErr);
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
    clearAgoraFallback();
    resetUserCard("kook");
    setSession({ me, phase: "ready", notice: null, error: null, loginTarget: null });
    void loadOpenFolders("kook", me.id);
    if (session.oopz) void loadRailOrder();
    void loadPeerVolumes(me.id);
    void loadShareAudio(me.id);
    void loadStageCollapsed(me.id);
    await startGateway(gen, "kook");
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
      clearAgoraFallback();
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
  st.oopzAccount++;
  oopzEnteredAccount = -1;
  st.oopzLoadedUid = "";
  clearAgoraFallback();
  resetUserCard("oopz");
  rememberOopz(profile);
  setSession({ oopz: profile, oopzNotice: null, error: null });
}

export async function enterWorkspace() {
  if (workspacePending) return workspacePending;
  const gen = st.account;
  const oopzGen = st.oopzAccount;
  const task = (async () => {
    if (kookLoginPending) await kookLoginPending.catch(() => false);
    if (gen !== st.account) return;
    if (!session.me && !session.oopz) return;
    if (session.me && kookEnteredAccount !== st.account) {
      await enter(pendingKookRaw ?? undefined);
      if (st.account === gen + 1 && kookEnteredAccount === st.account && oopzGen === st.oopzAccount && session.oopz && (oopzEnteredAccount !== st.oopzAccount || st.oopzLoadedUid !== session.oopz.uid)) {
        void enterOopz(false);
      }
      return;
    }
    setSession({ phase: "ready", error: null, loginTarget: null });
    if (oopzGen === st.oopzAccount && session.oopz && (oopzEnteredAccount !== st.oopzAccount || st.oopzLoadedUid !== session.oopz.uid)) {
      if (session.me) void enterOopz(false);
      else await enterOopz(true);
    }
  })();
  workspacePending = task;
  try {
    await task;
  } finally {
    if (workspacePending === task) workspacePending = null;
  }
}

export function openPlatformLogin(target: "kook" | "oopz") {
  closeUserCard();
  closeViewer();
  pauseActiveAudio();
  setUi("settings", null);
  setSession({ phase: "login", loginTarget: target });
}

function resetAllSessionStores(keepSettings = false) {
  resetUserCard();
  forgetAccountCache();
  dropSubscription();
  stopListeners();
  resetHistory();
  resetAccess();
  resetNav();
  resetOutbox();
  resetDm();
  resetUnread();
  resetGateway();
  resetEdit();
  resetFolderState();
  resetUi(keepSettings);
  resetVoice();
  resetShareAudio();
  clearActivityStatus();
  setSession({
    loadFailed: false,
    oopzLoadFailed: false,
    users: {},
    guilds: [],
    folders: null,
    oopzFolders: null,
    foldersFailed: false,
    railOrder: [],
    openFolders: { kook: [], oopz: [] },
    messages: {},
    history: {},
    outbox: {},
    unread: {},
    access: {},
    members: null,
    gateway: "offline",
    gatewayInfo: null,
    gateways: emptyGateways(),
    recovery: null,
    error: null,
    refs: { roles: {}, channels: {} },
    focus: null,
    dms: [],
    dmList: { ...DM_LIST0 },
    dmByUser: {},
  });
}

function resetKook(phase: "login" | "boot" | "ready", notice: string | null = null, keepSettings = false) {
  st.epoch++;
  st.account++;
  kookEnteredAccount = -1;
  pendingKookRaw = null;
  kookLoginPending = null;
  workspacePending = null;
  const keepOopz = phase !== "boot" && session.oopz !== null;
  if (!keepOopz) {
    oopzEnteredAccount = -1;
    st.oopzLoadedUid = "";
    resetAllSessionStores(keepSettings);
    setSession({ phase, notice, me: null });
    return;
  }
  forgetAccountCache();
  dropSubscription();
  resetNav("kook");
  clearActivityStatus("kook");
  resetUserCard("kook");

  const oopzGuilds = session.guilds.filter((g) => g.platform === "oopz");
  const oopzIds = new Set(oopzGuilds.map((g) => g.id));
  const oopzChanIds = new Set(oopzGuilds.flatMap((g) => g.groups.flatMap((grp) => grp.channels.map((c) => c.id))));
  const oopzDms = session.dms.filter((c) => c.platform === "oopz");
  const keepKeys = new Set<string>([...oopzChanIds, ...oopzDms.map((c) => dmKey(c.code))]);
  const keptDmByUser: Record<string, string> = {};
  for (const [k, v] of Object.entries(session.dmByUser)) if (k.startsWith("oopz:") && oopzDms.some((d) => d.code === v)) keptDmByUser[k] = v;
  const keptUnread: typeof session.unread = {};
  for (const [cid, u] of Object.entries(session.unread)) if (oopzIds.has(u.guildId)) keptUnread[cid] = u;
  const viewingOopz = oopzIds.has(ui.view) || (ui.view === DM_VIEW && (ui.target.kind !== "dm" || dmOf(ui.target.chatId)?.platform === "oopz"));
  const keptView = viewingOopz ? ui.view : "";
  const keptTarget = viewingOopz ? ui.target : NONE;
  setSession({
    phase,
    notice,
    loadFailed: false,
    me: null,
    guilds: oopzGuilds,
    folders: null,
    foldersFailed: false,
    railOrder: [],
    openFolders: { kook: [], oopz: [...session.openFolders.oopz] },
    messages: keepRecords(session.messages, keepKeys),
    history: keepRecords(session.history, keepKeys),
    outbox: keepRecords(session.outbox, keepKeys),
    unread: keptUnread,
    access: keepRecords(session.access, oopzIds),
    members: session.members && oopzIds.has(session.members.guildId) ? session.members : null,
    error: null,
    focus: session.focus && keepKeys.has(session.focus.channelId) ? session.focus : null,
    dms: oopzDms,
    dmByUser: keptDmByUser,
  });
  resetPlatformGateway("kook");
  resetFolderState("kook");
  resetUi(keepSettings);
  if (viewingOopz) setUi({ view: keptView, target: keptTarget });
  else if (oopzGuilds[0]) void selectGuild(oopzGuilds[0].id);
  if (voice.platform === "kook") {
    resetVoice();
    resetShareAudio();
  }
  const oopzUid = session.oopz?.uid;
  if (oopzUid && (phase === "ready" || oopzEnteredAccount === st.oopzAccount)) {
    syncActivePlatform("oopz");
    void loadPeerVolumes(oopzUid);
    void loadShareAudio(oopzUid);
    void loadStageCollapsed(oopzUid);
    void loadUnread("oopz");
  }
}

function clearOopzData() {
  resetUserCard("oopz");
  closeViewer();
  pauseActiveAudio();
  clearActivityStatus(session.me ? "oopz" : undefined);
  resetNav("oopz");
  resetPlatformGateway("oopz");
  st.oopzAccount++;
  oopzEnteredAccount = -1;
  st.oopzLoadedUid = "";
  const oopzGuilds = session.guilds.filter((g) => g.platform === "oopz");
  const oopzIds = new Set(oopzGuilds.map((g) => g.id));
  const oopzChanIds = new Set(oopzGuilds.flatMap((g) => g.groups.flatMap((grp) => grp.channels.map((c) => c.id))));
  const oopzDms = session.dms.filter((c) => c.platform === "oopz");
  const dropKeys = new Set<string>([...oopzChanIds, ...oopzDms.map((c) => dmKey(c.code))]);
  if (oopzIds.size) {
    setSession("guilds", session.guilds.filter((g) => g.platform !== "oopz"));
    setSession("access", produce((a: Record<string, (typeof session.access)[string]>) => {
      for (const id of oopzIds) delete a[id];
    }));
  }
  if (dropKeys.size) {
    setSession({
      messages: dropRecords(session.messages, dropKeys),
      history: dropRecords(session.history, dropKeys),
      outbox: dropRecords(session.outbox, dropKeys),
    });
    setSession("unread", produce((u: Record<string, (typeof session.unread)[string]>) => {
      for (const [cid, entry] of Object.entries(u)) if (oopzIds.has(entry.guildId)) delete u[cid];
    }));
  }
  if (oopzDms.length) {
    const keptDmByUser: Record<string, string> = {};
    for (const [k, v] of Object.entries(session.dmByUser)) if (!k.startsWith("oopz:")) keptDmByUser[k] = v;
    setSession({ dms: session.dms.filter((c) => c.platform !== "oopz"), dmByUser: keptDmByUser });
  }
  if (session.members && oopzIds.has(session.members.guildId)) closeMembers();
  resetFolderState("oopz");
  setSession({ oopzFolders: null, oopzLoadFailed: false, railOrder: [], openFolders: { kook: [...session.openFolders.kook], oopz: [] } });
  if (ui.target.kind === "dm" && oopzDms.some((c) => c.code === (ui.target.kind === "dm" ? ui.target.chatId : ""))) {
    st.epoch++;
    setUi({ target: NONE });
  }
  if (oopzIds.has(ui.view)) {
    const firstKook = session.guilds.find((g) => (g.platform ?? "kook") === "kook");
    if (firstKook) void selectGuild(firstKook.id);
    else {
      st.epoch++;
      setUi({ view: "", target: NONE });
    }
  }
  if (voice.platform === "oopz") {
    resetVoice();
    resetShareAudio();
    if (session.me) {
      void loadPeerVolumes(session.me.id);
      void loadShareAudio(session.me.id);
      void loadStageCollapsed(session.me.id);
    }
  }
  if (session.me) syncActivePlatform("kook");
}

function teardownWhenNoKook(keepLoginTarget: boolean) {
  st.epoch++;
  st.account++;
  kookEnteredAccount = -1;
  pendingKookRaw = null;
  kookLoginPending = null;
  workspacePending = null;
  resetAllSessionStores(false);
  setSession({ phase: "login", ...(keepLoginTarget ? {} : { loginTarget: null }) });
}

export function reset(phase: "login" | "boot", notice: string | null = null) {
  st.oopzAccount++;
  oopzEnteredAccount = -1;
  st.oopzLoadedUid = "";
  setSession({ oopz: null, oopzNotice: null, loginTarget: null, oopzFolders: null, oopzLoadFailed: false });
  resetKook(phase, notice);
}

export async function logoutKook() {
  const stayReady = session.phase === "ready" && session.oopz !== null;
  const keepSettings = stayReady && ui.settings !== null;
  resetKook(stayReady ? "ready" : "login", null, keepSettings);
  await api.logout().catch(report);
  if (session.oopz) void loadCustomGames();
}

export async function logoutOopz() {
  const wasLogin = session.phase === "login";
  clearOopzData();
  setSession({ oopz: null, oopzNotice: null });
  if (!session.me) teardownWhenNoKook(wasLogin);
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
  const shouldLeaveKook = voice.platform !== "oopz";
  const hadOopz = session.oopz !== null;
  const notice = expiredNotice(message);
  if (session.phase === "ready" && !hadOopz) {
    reset("login", notice);
    if (shouldLeaveKook) api.voiceLeave().catch(() => {});
    return;
  }
  const keepSettings = session.phase === "ready" && ui.settings !== null;
  resetKook(session.phase, notice, keepSettings);
  setSession("error", expiredNotice(message, "KOOK 登录已失效"));
  if (shouldLeaveKook) api.voiceLeave(hadOopz ? "kook" : undefined).catch(() => {});
  if (hadOopz && keepSettings && ui.settings === "activity") void loadCustomGames();
}
setUnauthorizedHandler(expire, () => st.account);

export function expireOopz(message: string, gen = st.oopzAccount) {
  if (gen !== st.oopzAccount || (session.phase !== "ready" && session.phase !== "login") || !session.oopz) return;
  const leaveOopzVoice = voice.platform === "oopz";
  const wasLogin = session.phase === "login";
  const msg = expiredNotice(message);
  clearOopzData();
  if (leaveOopzVoice) api.voiceLeave("oopz").catch(() => {});
  if (!session.me) {
    teardownWhenNoKook(wasLogin);
    setSession({
      oopz: null,
      oopzNotice: msg,
      ...(wasLogin ? { error: expiredNotice(message, "OOPZ 登录已失效") } : {}),
    });
    return;
  }
  setSession({ oopz: null, oopzNotice: msg, error: expiredNotice(message, "OOPZ 登录已失效") });
}
setOopzUnauthorizedHandler(expireOopz, () => st.oopzAccount);

export function skipRestore() {
  reset("login");
}
