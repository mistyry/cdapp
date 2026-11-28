import { api, MsgType, type DmChatDto, type Platform, type Raw } from "../../lib/api";
import type { Message } from "../types";
import { closeViewer, pauseActiveAudio } from "../mediaViewer";
import { closeUserCard } from "../userCard";
import { ui, setUi, DM_VIEW, currentChatCode } from "../ui";
import { applyMessageExtras, parse, parseMsgType, plainContent, remember, stamp, toMessage, toQuote, toUser } from "./convert";
import { firstSeen } from "./gateway";
import { append, deleted, freshen, genOf, listGen, loading, mergeMessages, patchHistory, removeMissing, settleFetched, trackFetch, untrackFetch } from "./history";
import { dmKey, dmUserKey, platformGen, platformMeId, report, scopedPlatform, session, setSession, st } from "./state";
import { readCurrent, reading } from "./unread";

const dmSeq: Record<Platform, number> = { kook: 0, oopz: 0 };

export function upsertDms(list: DmChatDto[], refresh?: { pageTotal: number; platform?: Platform }) {
  const byCode = new Map(session.dms.map((c) => [c.code, c]));
  const refreshPlatform = refresh?.platform ?? "kook";
  if (refresh) {
    const got = new Set(list.map((c) => c.code));
    const cutoff = list.length ? Math.min(...list.map((c) => c.latestAt)) : Infinity;
    for (const [code, c] of byCode) if ((c.platform ?? "kook") === refreshPlatform && !got.has(code) && (refresh.pageTotal <= 1 || c.latestAt >= cutoff)) byCode.delete(code);
  }
  for (const c of list) {
    const p = c.platform ?? refresh?.platform ?? "kook";
    const item = p === "oopz" && !c.platform ? { ...c, platform: p } : c;
    const old = byCode.get(c.code);
    let next = item;
    if (old && old.latestAt > item.latestAt) next = { ...item, preview: old.preview, latestAt: old.latestAt, unread: old.unread, readAt: Math.max(old.readAt, item.readAt) };
    else if (old && old.readAt > item.readAt && old.unread === 0 && item.latestAt <= old.readAt) next = { ...item, unread: 0, readAt: old.readAt };
    byCode.set(c.code, next);
    if (item.target.id) setSession("dmByUser", dmUserKey(item.target.id, p), item.code);
    remember({ id: item.target.id, name: item.target.nickname || item.target.username || "未知用户", tag: item.target.identifyNum || undefined, avatar: item.target.avatar || undefined, online: item.target.online, mobileOnline: item.target.online && Boolean(item.target.mobileOnline) });
  }
  for (const [user, code] of Object.entries(session.dmByUser)) {
    if (!byCode.has(code)) setSession("dmByUser", user, undefined!);
  }
  setSession("dms", [...byCode.values()].sort((a, b) => b.latestAt - a.latestAt));
}

export async function loadDms(more = false, platform?: Platform): Promise<boolean> {
  const l = session.dmList;
  const hasKook = Boolean(session.me);
  const hasOopz = Boolean(session.oopz);
  if (more && (l.loading || !l.loaded || l.page >= l.pageTotal || !hasKook)) return true;
  const wantKook = hasKook && (more || !platform || platform === "kook");
  const wantOopz = !more && hasOopz && (!platform || platform === "oopz");
  if (!wantKook && !wantOopz) return true;
  const gens = { kook: st.account, oopz: st.oopzAccount };
  const kSeq = wantKook ? ++dmSeq.kook : 0;
  const oSeq = wantOopz ? ++dmSeq.oopz : 0;
  const same = () =>
    (!wantKook || (gens.kook === st.account && kSeq === dmSeq.kook)) &&
    (!wantOopz || (gens.oopz === st.oopzAccount && oSeq === dmSeq.oopz));
  const page = more ? l.page + 1 : 1;
  setSession("dmList", { loading: true, failed: false });
  if (more || (wantKook && !wantOopz)) {
    try {
      const r = await api.dmChats(page, scopedPlatform("kook"));
      if (!same()) return true;
      upsertDms(r.items, more ? undefined : { pageTotal: r.pageTotal, platform: "kook" });
      setSession("dmList", { loaded: true, loading: false, failed: false, page: more ? page : Math.min(Math.max(1, session.dmList.page), Math.max(1, r.pageTotal)), pageTotal: r.pageTotal });
      return true;
    } catch (e) {
      if (!same()) return true;
      setSession("dmList", { loading: false, failed: true });
      if (ui.view === DM_VIEW) report(e);
      return false;
    }
  }
  const tasks: Array<{ platform: Platform; p: Promise<Awaited<ReturnType<typeof api.dmChats>>> }> = [];
  if (wantKook) tasks.push({ platform: "kook", p: api.dmChats(1, scopedPlatform("kook")) });
  if (wantOopz) tasks.push({ platform: "oopz", p: api.dmChats(1, "oopz") });
  const results = await Promise.allSettled(tasks.map((t) => t.p));
  if (!same()) return true;
  let ok = false;
  let firstErr: unknown;
  let kookPageTotal = session.dmList.pageTotal || 1;
  for (let i = 0; i < tasks.length; i++) {
    const res = results[i]!;
    const plat = tasks[i]!.platform;
    if (res.status === "fulfilled" && res.value && Array.isArray(res.value.items)) {
      ok = true;
      upsertDms(res.value.items, { pageTotal: res.value.pageTotal, platform: plat });
      if (plat === "kook") kookPageTotal = res.value.pageTotal;
    } else if (res.status === "rejected" && firstErr === undefined) {
      firstErr = res.reason;
    }
  }
  if (!ok) {
    setSession("dmList", { loading: false, failed: true });
    if (ui.view === DM_VIEW && firstErr !== undefined) report(firstErr);
    return false;
  }
  setSession("dmList", {
    loaded: true,
    loading: false,
    failed: false,
    page: wantKook ? Math.min(Math.max(1, session.dmList.page), Math.max(1, kookPageTotal)) : Math.max(1, session.dmList.page),
    pageTotal: wantKook ? kookPageTotal : Math.max(1, session.dmList.pageTotal),
  });
  return true;
}

export const dmOf = (code: string) => session.dms.find((c) => c.code === code);
export const dmPlatform = (code: string): Platform => dmOf(code)?.platform ?? "kook";

export async function selectDm(code: string) {
  if (!code) return;
  const p = dmPlatform(code);
  if (platformMeId(p)) void api.setActivePlatform(p).catch(() => {});
  const my = ++st.epoch;
  closeUserCard();
  closeViewer();
  pauseActiveAudio();
  setUi({ view: DM_VIEW, target: { kind: "dm", chatId: code } });
  if (!session.messages[dmKey(code)]) await loadDmHistory(code);
  if (my === st.epoch) readCurrent();
}

export const dmOpens = new Map<string, Promise<string | null>>();
export async function openDmWith(userId: string, platform: Platform = "kook"): Promise<string | null> {
  const me = platformMeId(platform);
  if (!userId || userId === me) return null;
  const ukey = dmUserKey(userId, platform);
  const known = session.dmByUser[ukey];
  if (known && dmOf(known)) {
    await selectDm(known);
    return known;
  }
  const my = ++st.epoch;
  const gen = platformGen(platform);
  let p = dmOpens.get(ukey);
  if (!p) {
    p = api.openDm(userId, scopedPlatform(platform)).then(
      (c) => {
        if (gen !== platformGen(platform)) return null;
        upsertDms([platform === "oopz" ? { ...c, platform } : c]);
        return c.code;
      },
      (e) => {
        if (gen === platformGen(platform)) report(e);
        return null;
      },
    ).finally(() => dmOpens.delete(ukey));
    dmOpens.set(ukey, p);
  }
  const code = await p;
  if (!code || gen !== platformGen(platform) || my !== st.epoch) return code;
  await selectDm(code);
  return code;
}

export const dmLoads = new Map<string, Promise<void>>();

export function loadDmHistory(code: string): Promise<void> {
  const key = dmKey(code);
  if (session.messages[key]) return refreshDm(code).then(() => {});
  const running = dmLoads.get(key);
  if (running) return running;
  const platform = dmPlatform(code);
  const gen = platformGen(platform);
  const p = (async () => {
    patchHistory(key, { failed: false, loading: true });
    loading.set(key, []);
    const log = trackFetch(key);
    try {
      const page = await api.dmMessages(code, undefined, scopedPlatform(platform));
      if (gen !== platformGen(platform)) return;
      const fetched = settleFetched(key, page.items.map(toMessage), log);
      const buffered = loading.get(key) ?? [];
      setSession("messages", key, (l) => mergeMessages(l ?? [], fetched, buffered));
      patchHistory(key, { end: page.end, loading: false });
    } catch (e) {
      if (gen !== platformGen(platform)) return;
      patchHistory(key, { failed: true, loading: false });
      if (currentChatCode() === code) report(e);
    } finally {
      untrackFetch(key, log);
      if (gen === platformGen(platform)) loading.delete(key);
    }
  })().finally(() => {
    if (gen === platformGen(platform)) dmLoads.delete(key);
  });
  dmLoads.set(key, p);
  return p;
}

export async function refreshDm(code: string): Promise<boolean> {
  const key = dmKey(code);
  const platform = dmPlatform(code);
  const gen = platformGen(platform);
  const lg = genOf(key);
  const known = new Set((session.messages[key] ?? []).map((m) => m.id));
  const log = trackFetch(key);
  try {
    const page = await api.dmMessages(code, undefined, scopedPlatform(platform));
    if (gen !== platformGen(platform) || lg !== genOf(key) || !session.messages[key]) return true;
    const fetched = settleFetched(key, page.items.map(toMessage), log);
    if (!known.size || fetched.some((m) => known.has(m.id)) || page.end) {
      removeMissing(key, fetched, known, page.end, log);
      setSession("messages", key, (l) => mergeMessages(freshen(l, fetched), fetched));
      if (page.end) patchHistory(key, { end: true });
    } else {
      listGen.set(key, genOf(key) + 1);
      setSession("messages", key, (l) => mergeMessages(fetched, l.filter((m) => !known.has(m.id))));
      patchHistory(key, { end: false, failed: false, loading: false });
    }
    return true;
  } catch (e) {
    if (gen === platformGen(platform) && currentChatCode() === code) report(e);
    return false;
  } finally {
    untrackFetch(key, log);
  }
}

export async function loadDmOlder(code: string) {
  const key = dmKey(code);
  const h = session.history[key];
  const list = session.messages[key];
  if (!h || !list || h.end || h.loading) return;
  const cursor = list[0]?.id;
  if (!cursor) return patchHistory(key, { end: true });
  const platform = dmPlatform(code);
  const gen = platformGen(platform);
  const lg = genOf(key);
  patchHistory(key, { loading: true, failed: false });
  try {
    const page = await api.dmMessages(code, cursor, scopedPlatform(platform));
    if (gen !== platformGen(platform) || !session.messages[key]) return;
    if (lg !== genOf(key)) return;
    const fresh = settleFetched(key, page.items.map(toMessage)).filter((m) => !session.messages[key].some((x) => x.id === m.id));
    if (fresh.length) setSession("messages", key, (l) => mergeMessages(fresh, l));
    patchHistory(key, { end: page.end || fresh.length === 0, loading: false });
  } catch {
    if (gen === platformGen(platform) && lg === genOf(key)) patchHistory(key, { failed: true, loading: false });
  }
}

export const dmMarking = new Map<string, number>();

export function readDm(code: string) {
  const c = dmOf(code);
  if (!c || c.unread === 0 || !reading()) return;
  const list = session.messages[dmKey(code)] ?? [];
  const last = list[list.length - 1];
  if (!last || last.id.startsWith("local-")) return;
  if ((dmMarking.get(code) ?? -1) >= last.createAt) return;
  dmMarking.set(code, last.createAt);
  const platform = c.platform ?? "kook";
  const gen = platformGen(platform);
  api.markDmRead(code, last.id, last.createAt, scopedPlatform(platform)).then(
    () => {
      if (gen !== platformGen(platform)) return;
      if (dmMarking.get(code) === last.createAt) dmMarking.delete(code);
      const i = session.dms.findIndex((x) => x.code === code);
      if (i >= 0 && session.dms[i].latestAt <= last.createAt) setSession("dms", i, { unread: 0, readAt: last.createAt });
    },
    () => {
      if (gen === platformGen(platform) && dmMarking.get(code) === last.createAt) dmMarking.delete(code);
    },
  );
}

export const dmUnreadTotal = () => session.dms.reduce((n, c) => n + c.unread, 0);

export function onPrivate(d: Raw) {
  const id = String(d.msgId ?? "");
  if (!firstSeen(id)) return;
  const platform: Platform = d.platform === "oopz" ? "oopz" : "kook";
  const content = parse(d.content);
  const extra: Raw = parse(content?.extra ?? d.extra) ?? {};
  const code = String(extra.code ?? "");
  if (!code) return;
  const key = dmKey(code);
  if (deleted.get(key)?.has(id)) return;
  const author = toUser(extra.author ?? { id: d.fromUserId });
  if (author.id) remember(author);
  const createAt = Number(d.msgTimestamp ?? Date.now());
  const type = parseMsgType(extra.type, content?.type, MsgType.TEXT);
  const rawTimestamp = extra.raw_timestamp ? String(extra.raw_timestamp) : undefined;
  const msg: Message = {
    id, author: author.id, createAt, ...stamp(createAt), type,
    content: String(content?.content ?? (typeof d.content === "string" ? d.content : "")),
    quote: toQuote(extra.quote, platform),
    name: author.name, avatar: author.avatar, system: Boolean(extra.author?.is_sys) || undefined,
    ...(platform === "oopz" ? { platform } : {}),
    ...(rawTimestamp ? { rawTimestamp } : {}),
  };
  applyMessageExtras(msg, extra);
  append(key, msg);
  noteDmMessage(code, msg);
}

export function noteDmMessage(code: string, msg: Message) {
  const i = session.dms.findIndex((c) => c.code === code);
  if (i < 0) {
    void loadDms();
    return;
  }
  const c = session.dms[i];
  const mine = msg.author === platformMeId(c.platform ?? msg.platform ?? "kook");
  if (msg.createAt < c.latestAt) {
    if (!mine) setSession("dms", i, "unread", c.unread + 1);
  } else {
    setSession("dms", i, {
      preview: plainContent(msg.type, msg.content, msg.attachment, msg.item, {
        sticker: msg.sticker,
        oopz: (c.platform ?? msg.platform) === "oopz",
      }),
      latestAt: msg.createAt,
      unread: mine ? c.unread : c.unread + 1,
    });
    setSession("dms", (l) => [...l].sort((a, b) => b.latestAt - a.latestAt));
  }
  if (currentChatCode() === code) readCurrent();
}

export function noteDmRead(c: Raw) {
  const code = String(c?.code ?? "");
  const time = Number(c?.last_read_time ?? 0);
  const i = code ? session.dms.findIndex((x) => x.code === code) : -1;
  if (i >= 0 && time > 0) {
    if (time >= session.dms[i].latestAt) setSession("dms", i, { unread: 0, readAt: Math.max(session.dms[i].readAt, time) });
  } else if (session.dmList.loaded) void loadDms();
}

export function resetDm() {
  dmOpens.clear();
  dmLoads.clear();
  dmSeq.kook++;
  dmSeq.oopz++;
  dmMarking.clear();
}
