import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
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
  onEvent, loadFolders, toGroups,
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

test("频道分组按 level 排序，顶层频道与分组交错，孤立频道归入顶层", async () => {
  const g = toGroups([
    raw("c2", "分组2", 0, "", 5), raw("x", "x", 1, "c2", 2), raw("w", "w", 1, "c2", 1),
    raw("top1", "top1", 1, "", 1), raw("c1", "分组1", 0, "", 3), raw("v", "v", 2, "c1", 0),
    raw("orphan", "o", 1, "gone", 4), raw("top0", "top0", 1, "", 0), raw("odd", "", 7, "c1", 1),
  ]);
  expect(g.map((x) => [x.loose ? "_" : x.name, x.channels.map((c) => c.id)])).toEqual([
    ["_", ["top0", "top1"]], ["分组1", ["v", "odd"]], ["_", ["orphan"]], ["分组2", ["w", "x"]],
  ]);
  expect(g[1].channels[1]).toMatchObject({ type: "unknown", name: "未知频道（类型 7）" });
  expect(toGroups([])).toEqual([]);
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
