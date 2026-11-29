import { mock } from "bun:test";
import type { SetStoreFunction } from "solid-js/store";
import type { State } from "../../session/state";
import type { VoicePeer } from "../../voice";

export type Call = { cmd: string; args: any; options?: any };

export const calls: Call[] = [];
export const pending: Array<{ cmd: string; args: any; resolve: (v: unknown) => void }> = [];
export const hold = new Set<string>();
export const auto: Record<string, (args: any, options?: any) => unknown> = {};
export const listeners = new Map<string, (e: { payload: any }) => void>();
export const listenCalls: string[] = [];
export const unlistenCalls: string[] = [];

const GATEWAY_CHANNELS = new Set(["gateway://status", "session://expired", "gateway://event"]);
export const gatewayListenCount = () => listenCalls.filter((name) => GATEWAY_CHANNELS.has(name)).length;
export const gatewayUnlistenCount = () => unlistenCalls.filter((name) => GATEWAY_CHANNELS.has(name)).length;
export const activeGatewayListeners = () => [...listeners.keys()].filter((name) => GATEWAY_CHANNELS.has(name));

export function installSessionMocks() {
  mock.module("@tauri-apps/api/core", () => ({
    invoke: (cmd: string, args: any, options?: any) => {
      calls.push({ cmd, args, options });
      if (hold.has(cmd)) return new Promise((resolve) => pending.push({ cmd, args, resolve }));
      const fn = auto[cmd];
      if (!fn) return Promise.resolve(null);
      return Promise.resolve(fn(args, options) ?? null);
    },
    Channel: class { onmessage: ((b: unknown) => void) | null = null; },
  }));
  mock.module("@tauri-apps/api/event", () => ({
    listen: async (name: string, cb: (e: { payload: any }) => void) => {
      listenCalls.push(name);
      listeners.set(name, cb);
      return () => {
        unlistenCalls.push(name);
        if (listeners.get(name) === cb) listeners.delete(name);
      };
    },
    emit: async () => {},
  }));
}

export function setAuto(next: Record<string, (args: any, options?: any) => unknown>) {
  for (const k of Object.keys(auto)) delete auto[k];
  Object.assign(auto, next);
}

export const VIEW = 1 << 11;
export const SEND = 1 << 12;
export const MANAGE = 1 << 13;
export const CONNECT = 1 << 15;
export const REACT = 1 << 18;
export const KIND = ["category", "text", "voice"] as const;

export const raw = (id: string, name: string, type = 1, parent = "", level = 0) =>
  ({ id, name, kind: KIND[type] ?? "unknown", rawType: type, parentId: parent || null, level, limit: 0 });
export const vraw = (id: string, overwrites: any[] = [], extra: any = {}) =>
  ({ ...raw(id, id, 2), overwrites, userOverwrites: [], ...extra });
export const withOw = (id: string, name: string, overwrites: any[]) =>
  ({ ...raw(id, name), overwrites, userOverwrites: [] });
export const access = (guildId: string, p: Partial<{ myRoles: number[]; everyone: number; roles: any[]; master: boolean }> = {}) => ({
  guildId,
  ownerId: "o",
  master: p.master ?? false,
  myRoles: p.myRoles ?? [],
  roles: [{ id: 0, name: "", color: 0, position: 999, hoist: false, permissions: p.everyone ?? (VIEW | SEND) }, ...(p.roles ?? [])],
});
export const pg = (items: unknown[], end = true) => ({ items, end });
export const flush = () => new Promise((r) => setTimeout(r, 0));
export const settle = async () => { for (let i = 0; i < 5; i++) await flush(); };
export const release = (cmd: string, v: unknown, match: (a: any) => boolean = () => true) => {
  const i = pending.findIndex((p) => p.cmd === cmd && match(p.args));
  if (i < 0) throw new Error(`没有挂起的 ${cmd}`);
  pending.splice(i, 1)[0].resolve(v);
};
export const reject = (kind: string, message = "x") => Promise.reject({ kind, message });
export const fail = (kind: string) => () => { throw { kind, message: kind }; };

export const m = (id: string, t: number, author = "x") => ({ id: `i${id}`, rong_id: id, author: { id: author }, content: id, create_at: t });
export const hist = (id: string, at: number, extra: Record<string, unknown> = {}) =>
  ({ id: `i-${id}`, rong_id: id, create_at: at, type: 9, content: id, author: { id: "u", username: "U" }, ...extra });
export const mem = (id: string, online = true, nickname = "") =>
  ({ id, username: `u${id}`, nickname, identifyNum: "0001", avatar: "", online, bot: false, roles: [], color: 0 });
export const mpage = (items: any[], page = 1, pageTotal = 1, online = 1, offline = 1) =>
  ({ items, page, pageTotal, total: online + offline, online, offline });

export const CODE_A = "a".repeat(32);
export const CODE_B = "b".repeat(32);
export const chat = (code: string, uid: string, latestAt: number, unread = 0, preview = "") =>
  ({ code, target: { id: uid, username: `u${uid}`, nickname: "", identifyNum: "0001", avatar: "", online: true, bot: false, system: false }, preview, latestAt, readAt: 0, unread });
export const dmMsg = (id: string, at: number, author = "u1") =>
  ({ id, type: 1, content: id, create_at: at, author: { id: author, username: `u${author}` } });
export const pm = (code: string, id: string, at: number, from = "u1") =>
  ({ type: 1, channelType: "PERSON", fromUserId: from, toUserId: "x", msgId: id, msgTimestamp: at, content: JSON.stringify({ content: id, extra: { code, type: 1, author: { id: from, username: `u${from}` } } }) });
export const pmStr = (code: string, id: string, at: number, from = "u1", extra: Record<string, unknown> = {}) =>
  ({ type: 1, channelType: "PERSON", fromUserId: from, toUserId: "x", msgId: id, msgTimestamp: at, content: JSON.stringify({ content: id, extra: JSON.stringify({ code, type: 1, author: { id: from, username: `u${from}` }, ...extra }) }) });
export const sysEv = (type: string, body: unknown) => ({ type: "SYS_MSG", content: JSON.stringify({ type, body }) });

export const peer = (id: string, extra: Partial<VoicePeer> = {}): VoicePeer =>
  ({ id, name: id, avatar: "", device: "pc", micOff: false, headsetOff: false, permissionSay: true, serverMute: false, ...extra });

export async function setupDmA(
  openDm: () => void,
  selectDm: (code: string) => Promise<void>,
  history = [dmMsg("d1", 1, "u1"), dmMsg("m1", 2, "me")],
) {
  auto.dm_chats = () => ({ items: [chat(CODE_A, "u1", 2)], page: 1, pageTotal: 1, total: 1 });
  auto.dm_messages = () => pg(history);
  openDm();
  await flush();
  await selectDm(CODE_A);
}

export function defaultKookAuto(): Record<string, (args: any, options?: any) => unknown> {
  return {
    guild_access: ({ guildId }) => ({
      guildId,
      ownerId: "o",
      master: false,
      myRoles: [],
      roles: [{ id: 0, name: "@全体成员", color: 0, position: 999, hoist: false, permissions: VIEW | SEND }],
    }),
    unread: () => [],
    messages: () => pg([]),
    channels: ({ guildId }) => (guildId === "gEmpty" ? [] : [raw(`${guildId}-voice`, "v", 2), raw(`${guildId}-t1`, "t1"), raw(`${guildId}-t2`, "t2")]),
  };
}

export async function resetKookSession(logout: () => Promise<void>, setSession: SetStoreFunction<State>) {
  calls.length = 0;
  hold.clear();
  pending.length = 0;
  listeners.clear();
  listenCalls.length = 0;
  unlistenCalls.length = 0;
  setAuto(defaultKookAuto());
  await logout();
  calls.length = 0;
  setSession({
    phase: "ready",
    me: { id: "me", name: "me", online: true },
    guilds: [{ id: "A", name: "A", groups: [] }, { id: "B", name: "B", groups: [] }, { id: "gEmpty", name: "E", groups: [] }],
  });
}

export const DEFAULT_OOPZ_PRIVS = [
  "MOVE_VOICE",
  "DISABLE_VOICE",
  "RECALL_MESSAGE",
  "REMOVE_MEMBER",
  "BLOCK_MEMBER",
] as const;

export function setupOopzAuto(
  permBits: number,
  extra?: Record<string, (args: any, options?: any) => unknown>,
  oopzPrivileges: readonly string[] = DEFAULT_OOPZ_PRIVS,
) {
  setAuto({
    guilds: ({ platform } = {}) =>
      platform === "oopz"
        ? [{ id: "og1", name: "Oopz域", icon: "" }]
        : [{ id: "kg1", name: "Kook服", icon: "" }],
    channels: ({ guildId }) =>
      guildId === "og1"
        ? [
            { id: "ot1", name: "文字厅", kind: "text", rawType: 1, parentId: null, level: 0, limit: 0 },
            { id: "ov1", name: "开黑房", kind: "voice", rawType: 2, parentId: null, level: 1, limit: 10, users: [{ id: "ou2", username: "队友", nickname: "队友", identifyNum: "2002", avatar: "", live: null, pid: "2002" }] },
            { id: "ov2", name: "二号房", kind: "voice", rawType: 2, parentId: null, level: 2, limit: 10, users: [] },
          ]
        : [
            { id: "kt1", name: "综合", kind: "text", rawType: 1, parentId: null, level: 0, limit: 0 },
            { id: "kv1", name: "语音", kind: "voice", rawType: 2, parentId: null, level: 1, limit: 0, users: [] },
          ],
    guild_access: ({ guildId, platform }) =>
      platform === "oopz" || guildId === "og1"
        ? {
            guildId,
            ownerId: "",
            master: false,
            myRoles: [1],
            roles: [{ id: 1, name: "全体成员", color: 0, position: 1, hoist: false, permissions: 0, kind: "everyone", rank: 1 }],
            privateChannels: [],
            everyoneRoleId: 1,
            privilegeKeys: [...oopzPrivileges],
            systemGroupId: "sys-1",
          }
        : {
            guildId,
            ownerId: "owner",
            master: false,
            myRoles: [1],
            roles: [
              { id: 0, name: "@全体成员", color: 0, position: 999, hoist: false, permissions: permBits, kind: "everyone", rank: -999 },
              { id: 1, name: "成员", color: 0, position: 1, hoist: false, permissions: permBits, kind: "custom", rank: -1 },
            ],
            everyoneRoleId: 0,
          },
    messages: () => ({ items: [], end: true }),
    dm_messages: () => ({ items: [], end: true }),
    unread: () => [],
    dm_chats: () => ({ items: [], page: 1, pageTotal: 1, total: 0 }),
    ...extra,
  });
}

export async function resetOopzSession(
  logout: () => Promise<void>,
  permBits: number,
  oopzPrivileges: readonly string[] = DEFAULT_OOPZ_PRIVS,
) {
  calls.length = 0;
  hold.clear();
  pending.length = 0;
  listeners.clear();
  setupOopzAuto(permBits, undefined, oopzPrivileges);
  await logout();
  calls.length = 0;
  listenCalls.length = 0;
  unlistenCalls.length = 0;
}
