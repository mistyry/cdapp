import { beforeAll, beforeEach, expect, test } from "bun:test";
import { fileURLToPath } from "node:url";
import {
  access,
  auto,
  calls,
  flush,
  hold,
  installSessionMocks,
  pg,
  raw,
  release,
  resetKookSession,
  sysEv,
} from "./helpers/sessionFixture";

installSessionMocks();

const {
  session, setSession, selectGuild, selectChannel, openDm, send, canSend, logout,
  onEvent, loadFolders, reloadChannels, toGroups,
} = await import("../session");
const { ui, setUi, currentKey } = await import("../ui");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const ids2 = (c: { users?: { id: string }[] }) => (c.users ?? []).map((u) => u.id);
const voiceOf = (gid: string) => session.guilds.find((g) => g.id === gid)!.groups.flatMap((g) => g.channels).find((c) => c.type === "voice")!;
const textOf = (gid: string, id: string) => session.guilds.find((g) => g.id === gid)!.groups.flatMap((g) => g.channels).find((c) => c.id === id)!;
const pushCh = (channelId: string, msgId: string, extra: Record<string, unknown>) =>
  onEvent({ type: "CHANNEL_MSG", channelType: "GROUP", toUserId: channelId, msgId, msgTimestamp: Date.now(), fromUserId: "u", content: JSON.stringify({ content: "x", extra: JSON.stringify(extra) }) });

test("进入服务器选中首个文字频道", async () => {
  await selectGuild("A");
  expect(ui.target).toEqual({ kind: "channel", guildId: "A", channelId: "A-t1" });
});

test("快速切换 A、B，A 的迟到结果不改变 B", async () => {
  hold.add("channels");
  const a = selectGuild("A");
  const b = selectGuild("B");
  release("channels", [raw("B-t1", "b")], (a) => a.guildId === "B");
  await b;
  release("channels", [raw("A-t1", "a")], (a) => a.guildId === "A");
  await a;
  expect(ui.view).toBe("B");
  expect(ui.target).toEqual({ kind: "channel", guildId: "B", channelId: "B-t1" });
});

test("迟到的历史消息不切走当前频道", async () => {
  await selectGuild("A");
  hold.add("messages");
  const slow = selectChannel("A-t2");
  const b = selectGuild("B");
  await flush();
  release("messages", pg([]), (a) => a.channelId === "B-t1");
  await b;
  release("messages", pg([]), (a) => a.channelId === "A-t2");
  await slow;
  await flush();
  expect(ui.target).toMatchObject({ channelId: "B-t1" });
});

test("切到私信入口后不能向旧频道发送", async () => {
  await selectGuild("A");
  openDm();
  expect(ui.target.kind).toBe("none");
  expect(canSend()).toBe(false);
  expect(send(ui.target, "hi")).toBe(false);
  expect(calls.some((c) => c.cmd === "send_message")).toBe(false);
});

test("空服务器没有发送目标", async () => {
  await selectGuild("A");
  await selectGuild("gEmpty");
  expect(ui.target.kind).toBe("none");
  expect(canSend()).toBe(false);
});

test("语音频道和未知频道不能成为发送目标", async () => {
  await selectGuild("A");
  await selectChannel("A-voice");
  await selectChannel("nope");
  expect(ui.target).toMatchObject({ channelId: "A-t1" });
  expect(canSend({ kind: "channel", guildId: "A", channelId: "A-voice" })).toBe(false);
});

test("引用与草稿按频道隔离，退出登录后清空", async () => {
  await selectGuild("A");
  setUi("replies", currentKey(), { id: "q", author: "x", text: "y" });
  setUi("drafts", currentKey(), "draft");
  await selectChannel("A-t2");
  expect(ui.replies[currentKey()]).toBeUndefined();
  expect(ui.drafts[currentKey()]).toBeUndefined();
  await selectChannel("A-t1");
  expect(ui.replies[currentKey()]?.id).toBe("q");
  await logout();
  expect(ui.target.kind).toBe("none");
  expect(Object.keys(ui.drafts)).toEqual([]);
  expect(Object.keys(ui.replies)).toEqual([]);
});

test("回到服务器时恢复上次频道", async () => {
  await selectGuild("A");
  await selectChannel("A-t2");
  await selectGuild("B");
  await selectGuild("A");
  expect(ui.target).toMatchObject({ channelId: "A-t2" });
});

test("频道加载失败可见且可重试", async () => {
  auto.channels = () => { throw new Error("x"); };
  await selectGuild("A").catch(() => {});
  expect(session.guilds.find((g) => g.id === "A")?.failed).toBe(true);
});

test("频道分组统一无分组前置、组内分桶按 level 稳定排序，孤立频道归入前置无分组", async () => {
  const g = toGroups([
    raw("c2", "分组2", 0, "", 5), raw("x", "x", 1, "c2", 2), raw("w", "w", 1, "c2", 1),
    raw("top1", "top1", 1, "", 1), raw("c1", "分组1", 0, "", 3), raw("v", "v", 2, "c1", 0),
    raw("orphan", "o", 1, "gone", 4), raw("top0", "top0", 1, "", 0), raw("odd", "", 7, "c1", 1),
  ]);
  expect(g.map((x) => [x.loose ? "_" : x.name, x.channels.map((c) => c.id)])).toEqual([
    ["_", ["top0", "top1", "orphan"]], ["分组1", ["v", "odd"]], ["分组2", ["w", "x"]],
  ]);
  expect(g[0].id).toBe("_0");
  expect(g[1].channels[1]).toMatchObject({ type: "unknown", name: "未知频道（类型 7）" });
  expect(toGroups([])).toEqual([]);
});

test("toGroups 新建高 level 无分组频道仍置分组前，组内新建文字与帖子仍在语音前且同 level 保序", () => {
  const g = toGroups([
    raw("cat1", "分组1", 0, "", 1),
    raw("cat2", "分组2", 0, "", 1),
    raw("v-low", "语音", 2, "cat1", 1),
    { id: "art-new", name: "新帖子", kind: "article", rawType: 4, parentId: "cat1", level: 200, limit: 0 },
    raw("t-same-a", "文A", 1, "cat1", 5),
    raw("t-same-b", "文B", 1, "cat1", 5),
    raw("t-new", "新文字", 1, "cat1", 200),
    raw("loose-voice", "顶语音", 2, "", 1),
    raw("loose-new", "顶新文", 1, "", 200),
  ]);
  expect(g.map((x) => [x.loose ? x.id : x.name, x.channels.map((c) => c.id)])).toEqual([
    ["_0", ["loose-new", "loose-voice"]],
    ["分组1", ["t-same-a", "t-same-b", "art-new", "t-new", "v-low"]],
    ["分组2", []],
  ]);
});

test("未知类型频道不会被选为发送目标", async () => {
  auto.channels = () => [raw("A-odd", "odd", 7), raw("A-t", "t")];
  await selectGuild("A");
  expect(ui.target).toEqual({ kind: "channel", guildId: "A", channelId: "A-t" });
  await selectChannel("A-odd");
  expect(ui.target).toEqual({ kind: "channel", guildId: "A", channelId: "A-t" });
});

test("服务器文件夹：读取、失败降级与迟到结果", async () => {
  auto.guild_folders = () => ({ bad: true });
  await loadFolders();
  expect(session.folders).toEqual([]);
  expect(session.foldersFailed).toBe(false);
  hold.add("guild_folders");
  const first = loadFolders();
  const second = loadFolders();
  release("guild_folders", [{ id: "f", name: "n", color: null, guild_ids: ["g1"] }]);
  release("guild_folders", [{ id: "", name: "", color: null, guild_ids: ["g1"] }]);
  await Promise.all([first, second]);
  expect(session.folders).toEqual([{ id: "", name: "", color: null, guildIds: ["g1"] }]);
  hold.clear();
  auto.guild_folders = () => { throw new Error("x"); };
  await loadFolders();
  expect(session.foldersFailed).toBe(true);
  expect(session.folders).toEqual([{ id: "", name: "", color: null, guildIds: ["g1"] }]);
  hold.add("guild_folders");
  const late = loadFolders();
  await logout();
  release("guild_folders", [{ id: "f", name: "n", color: null, guild_ids: ["g1"] }]);
  await late;
  expect(session.folders).toBeNull();
  expect(calls.some((c) => c.cmd === "guild_folders" && c.args)).toBe(false);
});

test("频道列表中的语音成员显示在频道下", async () => {
  auto.channels = ({ guildId }) => [{ ...raw(`${guildId}-voice`, "v", 2), users: [{ id: "u1", username: "a", nickname: "甲", identifyNum: "1", avatar: "" }] }, raw(`${guildId}-t1`, "t1")];
  await selectGuild("A");
  expect(voiceOf("A").users?.map((u) => [u.id, u.name])).toEqual([["u1", "甲"]]);
});

test("进出语音频道事件更新成员，加入其他频道时从原频道移出", async () => {
  auto.channels = ({ guildId }) => [raw(`${guildId}-voice`, "v", 2), raw(`${guildId}-voice2`, "v2", 2), raw(`${guildId}-t1`, "t1")];
  await selectGuild("A");
  const voices = () => session.guilds[0].groups.flatMap((g) => g.channels).filter((c) => c.type === "voice");
  onEvent(sysEv("joined_channel", { id: "u2", username: "b", channel: { id: "A-voice", guild_id: "A" } }));
  expect(ids2(voices()[0])).toEqual(["u2"]);
  onEvent(sysEv("joined_channel", { id: "u2", username: "b", nickname: "乙", channel: { id: "A-voice", guild_id: "A" } }));
  expect(voices()[0].users?.map((u) => u.name)).toEqual(["乙"]);
  onEvent(sysEv("joined_channel", { id: "u2", username: "b", channel: { id: "A-voice2", guild_id: "A" } }));
  expect(ids2(voices()[0])).toEqual([]);
  expect(ids2(voices()[1])).toEqual(["u2"]);
  onEvent(sysEv("exited_channel", { id: "u2", channel: { id: "A-voice2", guild_id: "A" } }));
  expect(ids2(voices()[1])).toEqual([]);
});

test("未加载服务器的进出事件被忽略", () => {
  const before = JSON.stringify(session.guilds);
  onEvent(sysEv("joined_channel", { id: "u3", channel: { id: "x", guild_id: "zz" } }));
  expect(JSON.stringify(session.guilds)).toBe(before);
});

test("频道预览取自频道列表并随推送更新", async () => {
  auto.channels = ({ guildId }) => [{ ...raw(`${guildId}-t1`, "t1"), preview: "甲：旧" }, raw(`${guildId}-t2`, "t2")];
  await selectGuild("A");
  expect(textOf("A", "A-t1").preview).toBe("甲：旧");
  expect(textOf("A", "A-t2").preview).toBeUndefined();
  pushCh("A-t2", "m-new", { author: { id: "u", username: "u", nickname: "服务器昵称" }, last_msg_content: "服务器昵称：新" });
  expect(textOf("A", "A-t2").preview).toBe("服务器昵称：新");
  pushCh("A-t1", "m-open", { author: { id: "u", username: "u", nickname: "服务器昵称" }, last_msg_content: "服务器昵称：x" });
  expect(session.messages["A-t1"]?.slice(-1)[0]?.name).toBe("服务器昵称");
});

test("热切已加载服务器直接切换目标频道，且浏览器态索引与 reconcile 保留频道对象引用", async () => {
  const child = Bun.spawn({
    cmd: [process.execPath, "--conditions=browser", "-e", `
      import { mock } from "bun:test";
      import { createEffect, createRoot } from "solid-js";
      let rev = 1;
      mock.module("@tauri-apps/api/core", () => ({
        invoke: async (cmd, args) => {
          if (cmd === "guild_access") {
            return {
              guildId: args.guildId,
              ownerId: "o",
              master: false,
              myRoles: [],
              roles: [{ id: 0, name: "", color: 0, position: 999, hoist: false, permissions: (1 << 11) | (1 << 12) }],
            };
          }
          if (cmd === "channels") {
            const g = args.guildId;
            return [
              { id: g + "-t1", name: "t1-v" + rev, kind: "text", rawType: 1, parentId: null, level: 0, limit: 0 },
              { id: g + "-t2", name: "t2", kind: "text", rawType: 1, parentId: null, level: 1, limit: 0 },
              ...(rev >= 2 && g === "A" ? [{ id: "A-t3", name: "t3", kind: "text", rawType: 1, parentId: null, level: 2, limit: 0 }] : []),
            ];
          }
          if (cmd === "messages") return { items: [], end: true };
          return null;
        },
        Channel: class {},
      }));
      mock.module("@tauri-apps/api/event", () => ({ listen: async () => () => {}, emit: async () => {} }));
      const state = await import("./src/stores/session/state.ts");
      const nav = await import("./src/stores/session/nav.ts");
      const uiMod = await import("./src/stores/ui.ts");
      state.setSession({
        phase: "ready",
        me: { id: "me", name: "me", online: true },
        guilds: [
          { id: "A", name: "A", groups: [] },
          { id: "B", name: "B", groups: [] },
        ],
      });
      await nav.selectGuild("A");
      await nav.selectGuild("B");
      const refBefore = state.channelById("A-t1")?.channel;
      const targets = [];
      const dispose = createRoot((d) => {
        createEffect(() => {
          const t = uiMod.ui.target;
          targets.push(t.kind === "channel" ? t.channelId : t.kind);
        });
        return d;
      });
      targets.length = 0;
      await nav.selectGuild("A");
      await new Promise((r) => setTimeout(r, 10));
      const refAfterSame = state.channelById("A-t1")?.channel;
      rev = 2;
      await nav.reloadChannels("A");
      const refAfterAdd = state.channelById("A-t1")?.channel;
      const added = state.channelById("A-t3")?.channel;
      dispose();
      console.log(JSON.stringify({
        targets,
        sameRefReload: refBefore === refAfterSame,
        sameRefAdd: refBefore === refAfterAdd,
        updatedName: refAfterAdd?.name,
        addedId: added?.id ?? null,
      }));
    `],
    cwd: fileURLToPath(new URL("../../../", import.meta.url)),
    stdout: "pipe",
    stderr: "pipe",
  });
  const output = await new Response(child.stdout).text();
  const error = await new Response(child.stderr).text();
  expect(await child.exited).toBe(0);
  expect(error).toBe("");
  expect(JSON.parse(output)).toEqual({
    targets: ["A-t1"],
    sameRefReload: true,
    sameRefAdd: true,
    updatedName: "t1-v2",
    addedId: "A-t3",
  });
});

test("热切无可用频道的已加载服务器时，频道或权限刷新后自动补选可用频道", async () => {
  await selectGuild("gEmpty");
  expect(ui.target.kind).toBe("none");
  await selectGuild("B");

  auto.channels = ({ guildId }) =>
    guildId === "gEmpty" ? [raw("gEmpty-t1", "新文字")] : [raw(`${guildId}-t1`, "t1")];
  await selectGuild("gEmpty");
  expect(ui.view).toBe("gEmpty");
  expect(ui.target).toEqual({ kind: "channel", guildId: "gEmpty", channelId: "gEmpty-t1" });

  auto.guild_access = ({ guildId }) => access(guildId, { everyone: guildId === "A" ? 0 : undefined });
  await selectGuild("A");
  expect(ui.target.kind).toBe("none");
  await selectGuild("B");

  hold.add("guild_access");
  hold.add("channels");
  const hot = selectGuild("A");
  expect(ui.view).toBe("A");
  expect(ui.target.kind).toBe("none");
  release("channels", [raw("A-t1", "t1")], (a) => a.guildId === "A");
  await flush();
  expect(ui.target.kind).toBe("none");
  release("guild_access", access("A"), (a) => a.guildId === "A");
  await hot;
  expect(ui.target).toEqual({ kind: "channel", guildId: "A", channelId: "A-t1" });
});

test("热切无可用频道的服务器期间切走后，旧刷新完成不覆盖当前目标", async () => {
  await selectGuild("gEmpty");
  await selectGuild("B");

  hold.add("channels");
  const stale = selectGuild("gEmpty");
  expect(ui.view).toBe("gEmpty");
  hold.delete("channels");
  await selectGuild("A");
  expect(ui.target).toEqual({ kind: "channel", guildId: "A", channelId: "A-t1" });
  release("channels", [raw("gEmpty-t1", "新文字")], (a) => a.guildId === "gEmpty");
  await stale;
  expect(ui.view).toBe("A");
  expect(ui.target).toEqual({ kind: "channel", guildId: "A", channelId: "A-t1" });
});

test("reloadChannels 同服务器并发调用复用在途请求并合并为至多两次拉取", async () => {
  await selectGuild("A");
  calls.length = 0;

  hold.add("channels");
  const p1 = reloadChannels("A");
  const p2 = reloadChannels("A");
  const p3 = reloadChannels("A");
  expect(p2).toBe(p1);
  expect(p3).toBe(p1);
  expect(calls.filter((c) => c.cmd === "channels").length).toBe(1);

  hold.delete("channels");
  auto.channels = () => [raw("A-v2", "新频道")];
  release("channels", [raw("A-v1", "旧频道")], (a) => a.guildId === "A");
  await Promise.all([p1, p2, p3]);
  expect(textOf("A", "A-v1").name).toBe("旧频道");
  expect(calls.filter((c) => c.cmd === "channels").length).toBe(1);

  const p4 = reloadChannels("A");
  await p4;
  expect(calls.filter((c) => c.cmd === "channels").length).toBe(2);
  expect(textOf("A", "A-v2").name).toBe("新频道");
});

test("reloadChannels 遇到 rate_limited 自动退避重试并更新频道列表，登出时取消挂起重试", async () => {
  await selectGuild("A");
  calls.length = 0;

  let hits = 0;
  auto.channels = () => {
    hits++;
    if (hits === 1) throw { kind: "rate_limited", message: "请求过于频繁" };
    return [raw("A-retry", "重试成功")];
  };
  await reloadChannels("A");
  expect(hits).toBe(1);
  await new Promise((r) => setTimeout(r, 1350));
  expect(hits).toBe(2);
  expect(textOf("A", "A-retry").name).toBe("重试成功");

  let afterLogoutHits = 0;
  auto.channels = () => {
    afterLogoutHits++;
    throw { kind: "rate_limited", message: "请求过于频繁" };
  };
  await reloadChannels("A");
  expect(afterLogoutHits).toBe(1);
  await logout();
  await new Promise((r) => setTimeout(r, 1350));
  expect(afterLogoutHits).toBe(1);
});
