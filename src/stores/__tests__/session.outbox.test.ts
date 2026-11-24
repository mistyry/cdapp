import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  VIEW,
  SEND,
  CONNECT,
  access,
  auto,
  calls,
  fail,
  flush,
  hold,
  installSessionMocks,
  m,
  pg,
  raw,
  release,
  resetKookSession,
  settle,
} from "./helpers/sessionFixture";

installSessionMocks();

const {
  session, setSession, selectGuild, selectChannel, send, logout,
  retry, verify, discard, onEvent, plainContent, stageFiles, submit,
  cancelUpload, unstage, onUploadProgress, cardFileSrcs, enterVoice, SEND_BLOCK_TEXT,
} = await import("../session");
const { ui, setUi, currentKey } = await import("../ui");
const vs = await import("../voice");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const T1 = { kind: "channel", guildId: "A", channelId: "A-t1" } as const;
const box = () => session.outbox["A-t1"] ?? [];
const ids = (c: string) => session.messages[c].map((x) => x.id);
const file = (name: string, size: number, type = "") => new File([new Uint8Array(size)], name, { type });
const uploads = () => calls.filter((c) => c.cmd === "upload");
const sends = () => calls.filter((c) => c.cmd === "send_message");
const ev = (generation: number, event: import("../voice").VoiceEvent, channelId = "V1") => vs.onVoiceEvent({ generation, channelId, event });

test("发送结果写回发起时的频道", async () => {
  await selectGuild("A");
  const target = ui.target;
  hold.add("send_message");
  expect(send(target, "hello")).toBe(true);
  await selectChannel("A-t2");
  release("send_message", { msg_id: "m1", msg_timestamp: 1 });
  await flush();
  expect(calls.find((c) => c.cmd === "send_message")!.args.channelId).toBe("A-t1");
  expect(session.messages["A-t1"].map((m) => m.id)).toEqual(["m1"]);
  expect(session.messages["A-t2"]).toEqual([]);
});

test("发送期间显示发送中，成功后只留一条消息", async () => {
  await selectGuild("A");
  hold.add("send_message");
  send(T1, "x");
  expect(box().map((o) => o.status)).toEqual(["sending"]);
  release("send_message", { msg_id: "m1", msg_timestamp: 5 });
  await flush();
  expect(box()).toEqual([]);
  expect(session.messages["A-t1"].map((m) => m.id)).toEqual(["m1"]);
});

test("确定未发出时为失败，可重试且不重复", async () => {
  await selectGuild("A");
  auto.send_message = fail("not_sent");
  send(T1, "x", { id: "q", author: "a", text: "t" });
  await flush();
  expect(box()[0]).toMatchObject({ status: "failed", text: "x", reply: { id: "q" } });
  auto.send_message = () => ({ msg_id: "m1", msg_timestamp: 5 });
  retry("A-t1", box()[0].localId);
  await flush();
  expect(box()).toEqual([]);
  expect(calls.filter((c) => c.cmd === "send_message").slice(-1)[0].args.quote).toBe("q");
  expect(session.messages["A-t1"].length).toBe(1);
});

test("结果不确定时不允许直接重试，历史同文不自动判定送达", async () => {
  await selectGuild("A");
  auto.send_message = fail("uncertain");
  send(T1, "same");
  await flush();
  const o = box()[0];
  expect(o.status).toBe("uncertain");
  retry("A-t1", o.localId);
  await flush();
  expect(calls.filter((c) => c.cmd === "send_message").length).toBe(1);
  auto.messages = () => pg([{ id: "srv", author: { id: "me" }, content: "same", create_at: o.createAt + 10 }]);
  await verify("A-t1", o.localId);
  expect(box()[0]).toMatchObject({ status: "uncertain", error: "无法确认发送结果" });
  expect(session.messages["A-t1"].map((m) => m.id)).toEqual(["srv"]);
  expect(calls.filter((c) => c.cmd === "send_message").length).toBe(1);
});

test("核对未找到时保持结果不确定", async () => {
  await selectGuild("A");
  auto.send_message = fail("uncertain");
  send(T1, "lost");
  await flush();
  await verify("A-t1", box()[0].localId);
  expect(box()[0]).toMatchObject({ status: "uncertain", error: "无法确认发送结果" });
});

test("无法识别的错误按不确定处理", async () => {
  await selectGuild("A");
  auto.send_message = () => { throw "boom"; };
  send(T1, "x");
  await flush();
  expect(box()[0].status).toBe("uncertain");
});

test("放弃失败消息时交回输入框且不覆盖新草稿", async () => {
  await selectGuild("A");
  auto.send_message = fail("not_sent");
  send(T1, "first", { id: "q", author: "a", text: "t" });
  send(T1, "second");
  await flush();
  discard("A-t1", box()[0].localId, true);
  expect(ui.drafts["channel:A-t1"]).toBe("first");
  expect(ui.replies["channel:A-t1"]?.id).toBe("q");
  discard("A-t1", box()[0].localId, true);
  expect(ui.drafts["channel:A-t1"]).toBe("first");
});

test("发送中切换频道，结果仍在原频道", async () => {
  await selectGuild("A");
  auto.send_message = fail("not_sent");
  send(T1, "x");
  await selectChannel("A-t2");
  await flush();
  expect(session.outbox["A-t2"] ?? []).toEqual([]);
  expect(box()[0].status).toBe("failed");
});

test("退出登录清空待发列表，迟到响应不写回", async () => {
  await selectGuild("A");
  hold.add("send_message");
  send(T1, "x");
  await logout();
  release("send_message", { msg_id: "m1" });
  await flush();
  expect(session.outbox).toEqual({});
  expect(session.messages).toEqual({});
});

test("被限流的发送标为失败而非不确定", async () => {
  await selectGuild("A");
  auto.send_message = () => { throw { kind: "rate_limited", message: "请求过于频繁" }; };
  send(ui.target, "hi");
  await flush(); await flush();
  expect(session.outbox["A-t1"]?.[0]).toMatchObject({ status: "failed" });
});

test("附件检查：空文件与超过 5 MB 被拒绝，图片按类型识别", async () => {
  await selectGuild("A");
  const errs = stageFiles(ui.target, [file("e.txt", 0), file("big.bin", 5 * 1024 * 1024 + 1), file("ok.png", 5 * 1024 * 1024, "image/png"), file("a.exe", 3)]);
  expect(errs.length).toBe(2);
  expect(ui.staged[currentKey()].map((f) => [f.name, f.image])).toEqual([["ok.png", true], ["a.exe", false]]);
});

test("文字与图片混合：文字在前、引用附在首条，图片上传后以类型 2 发送", async () => {
  await selectGuild("A");
  auto.upload = () => ({ url: "https://img/a.png" });
  auto.send_message = ({ kind }) => ({ msg_id: `m${kind}`, msg_timestamp: 1 });
  stageFiles(ui.target, [file("a.png", 4, "image/png")]);
  expect(submit(ui.target, "hi", { id: "q", author: "x", text: "t" })).toBe(true);
  expect(ui.staged[currentKey()]).toEqual([]);
  await settle();
  const s = sends();
  expect(s.map((c) => [c.args.kind, c.args.content, c.args.quote])).toEqual([[9, "hi", "q"], [2, "https://img/a.png", undefined]]);
  expect(uploads()[0].options.headers["x-file-name"]).toBe("a.png");
  expect(session.messages["A-t1"].map((m) => m.type)).toEqual([9, 2]);
  expect(box()).toEqual([]);
});

test("文件以类型 4 发送，本地回显为文件卡片，网关回显不重复", async () => {
  await selectGuild("A");
  auto.upload = () => ({ url: "https://f/x.zip" });
  auto.send_message = () => ({ msg_id: "mf", msg_timestamp: 1 });
  stageFiles(ui.target, [file("x.zip", 10)]);
  submit(ui.target, "");
  await settle();
  expect(sends()[0].args.kind).toBe(4);
  const msg = session.messages["A-t1"][0];
  expect(msg.type).toBe(10);
  expect(plainContent(msg.type, msg.content)).toBe("[文件] x.zip");
  onEvent({ type: "CHANNEL_MSG", msgId: "mf", toUserId: "A-t1", content: JSON.stringify({ content: msg.content }), extra: JSON.stringify({ type: 4, author: { id: "me" } }) });
  expect(session.messages["A-t1"].length).toBe(1);
});

test("附件绑定选择时的会话：切换频道后发送仍发往原频道", async () => {
  await selectGuild("A");
  const t1 = ui.target;
  stageFiles(t1, [file("a.png", 4, "image/png")]);
  await selectChannel("A-t2");
  expect(ui.staged[currentKey()] ?? []).toEqual([]);
  hold.add("upload");
  auto.send_message = () => ({ msg_id: "m1", msg_timestamp: 1 });
  submit(t1, "");
  await settle();
  release("upload", { url: "https://img/a.png" });
  await settle();
  expect(sends()[0].args.channelId).toBe("A-t1");
  expect(session.outbox["A-t2"] ?? []).toEqual([]);
});

test("上传进度与取消：取消后迟到结果被丢弃，重试重新上传", async () => {
  await selectGuild("A");
  hold.add("upload");
  stageFiles(ui.target, [file("a.png", 100, "image/png")]);
  submit(ui.target, "");
  await settle();
  const id = uploads()[0].options.headers["x-upload-id"];
  onUploadProgress({ id, sent: 40, total: 100 });
  expect(box()[0]).toMatchObject({ status: "uploading", file: { sent: 40 } });
  cancelUpload("A-t1", box()[0].localId);
  expect(calls.find((c) => c.cmd === "upload_cancel")!.args.id).toBe(id);
  expect(box()[0]).toMatchObject({ status: "failed", error: "已取消" });
  release("upload", { url: "https://img/late.png" });
  await settle();
  expect(sends()).toEqual([]);
  expect(box()[0].file!.url).toBeUndefined();
  hold.clear();
  auto.upload = () => ({ url: "https://img/a.png" });
  auto.send_message = () => ({ msg_id: "m1", msg_timestamp: 1 });
  retry("A-t1", box()[0].localId);
  await settle();
  expect(uploads().length).toBe(2);
  expect(uploads()[1].options.headers["x-upload-id"]).not.toBe(id);
  expect(sends().map((c) => c.args.content)).toEqual(["https://img/a.png"]);
  expect(box()).toEqual([]);
});

test("上传失败可重试；上传成功发送失败后重试不重新上传", async () => {
  await selectGuild("A");
  auto.upload = fail("rejected");
  stageFiles(ui.target, [file("a.png", 4, "image/png")]);
  submit(ui.target, "");
  await settle();
  expect(box()[0]).toMatchObject({ status: "failed" });
  expect(sends()).toEqual([]);
  auto.upload = () => ({ url: "https://img/a.png" });
  auto.send_message = fail("not_sent");
  retry("A-t1", box()[0].localId);
  await settle();
  expect(box()[0]).toMatchObject({ status: "failed", file: { url: "https://img/a.png" } });
  auto.send_message = () => ({ msg_id: "m1", msg_timestamp: 1 });
  retry("A-t1", box()[0].localId);
  await settle();
  expect(uploads().length).toBe(2);
  expect(sends().length).toBe(2);
  expect(box()).toEqual([]);
});

test("相同图片地址不能确认发送结果", async () => {
  await selectGuild("A");
  auto.upload = () => ({ url: "https://img/a.png" });
  auto.send_message = fail("uncertain");
  stageFiles(ui.target, [file("a.png", 4, "image/png")]);
  submit(ui.target, "");
  await settle();
  expect(box()[0].status).toBe("uncertain");
  retry("A-t1", box()[0].localId);
  await settle();
  expect(sends().length).toBe(1);
  auto.messages = () => pg([{ rong_id: "m1", type: 2, content: "https://img/a.png", create_at: Date.now(), author: { id: "me" } }]);
  await verify("A-t1", box()[0].localId);
  expect(box()[0]).toMatchObject({ status: "uncertain", error: "无法确认发送结果" });
  expect(sends().length).toBe(1);
  expect(session.messages["A-t1"].map((m) => m.id)).toContain("m1");
});

test("放弃失败的附件后放回附件栏，不丢失；移除附件释放", async () => {
  await selectGuild("A");
  auto.upload = fail("not_sent");
  stageFiles(ui.target, [file("a.png", 4, "image/png")]);
  submit(ui.target, "");
  await settle();
  discard("A-t1", box()[0].localId, true);
  expect(box()).toEqual([]);
  expect(ui.staged[currentKey()].map((f) => f.name)).toEqual(["a.png"]);
  unstage(currentKey(), ui.staged[currentKey()][0].id);
  expect(ui.staged[currentKey()]).toEqual([]);
});

test("退出登录后迟到的上传结果不发送、不写入新会话", async () => {
  await selectGuild("A");
  hold.add("upload");
  stageFiles(ui.target, [file("a.png", 4, "image/png")]);
  submit(ui.target, "");
  await settle();
  const id = uploads()[0].options.headers["x-upload-id"];
  await logout();
  expect(calls.some((c) => c.cmd === "upload_cancel" && c.args.id === id)).toBe(true);
  setSession({ phase: "ready", me: { id: "me", name: "me", online: true }, guilds: [{ id: "A", name: "A", groups: [] }] });
  release("upload", { url: "https://img/a.png" });
  await settle();
  expect(sends()).toEqual([]);
  expect(session.outbox).toEqual({});
});

test("多个附件按选择顺序发送：文字先发，后选的小文件先传完也等前一条发出", async () => {
  await selectGuild("A");
  hold.add("upload");
  hold.add("send_message");
  stageFiles(ui.target, [file("big.zip", 400), file("s.png", 4, "image/png")]);
  submit(ui.target, "hi", { id: "q", author: "x", text: "t" });
  await settle();
  expect(sends().map((c) => c.args.content)).toEqual(["hi"]);
  release("upload", { url: "https://img/s.png" }, (b) => b.length === 4);
  await settle();
  expect(sends().length).toBe(1);
  release("send_message", { msg_id: "t", msg_timestamp: 1 });
  await settle();
  expect(sends().length).toBe(1);
  release("upload", { url: "https://f/big.zip" }, (b) => b.length === 400);
  await settle();
  expect(sends().map((c) => c.args.content)).toEqual(["hi", "https://f/big.zip"]);
  release("send_message", { msg_id: "b", msg_timestamp: 2 });
  await settle();
  expect(sends().map((c) => [c.args.content, c.args.quote])).toEqual([["hi", "q"], ["https://f/big.zip", undefined], ["https://img/s.png", undefined]]);
  release("send_message", { msg_id: "s", msg_timestamp: 3 });
  await settle();
  expect(box()).toEqual([]);
});

test("文件卡片地址解析不改变发送结果的不确定状态", async () => {
  await selectGuild("A");
  auto.upload = () => ({ url: "https://f/x.zip" });
  auto.send_message = fail("uncertain");
  stageFiles(ui.target, [file("x.zip", 10)]);
  submit(ui.target, "");
  await settle();
  const escaped = '[{"type":"card","modules":[{"type":"file","title":"x.zip","src":"https:\\/\\/f\\/x.zip"}]}]';
  expect(cardFileSrcs(escaped)).toEqual(["https://f/x.zip"]);
  auto.messages = () => pg([{ rong_id: "m1", type: 10, content: escaped, create_at: Date.now(), author: { id: "me" } }]);
  await verify("A-t1", box()[0].localId);
  expect(box()[0]).toMatchObject({ status: "uncertain", error: "无法确认发送结果" });
  expect(sends().length).toBe(1);
});

for (const scenario of [
  { name: "发送前同文", offsets: [-59000], end: true },
  { name: "多个发送后同文", offsets: [1, 2], end: true },
  { name: "非完整空页", offsets: [], end: false },
]) {
  test("核对" + scenario.name + "保持不确定并可取回编辑", async () => {
    await selectGuild("A");
    auto.send_message = fail("uncertain");
    send(T1, "same");
    await flush();
    const o = box()[0];
    auto.messages = () => pg(scenario.offsets.map((offset, i) => ({ ...m("old-" + i, o.createAt + offset, "me"), content: "same" })), scenario.end);
    await verify("A-t1", o.localId);
    expect(box()[0]).toMatchObject({ status: "uncertain", text: "same", error: "无法确认发送结果" });
    retry("A-t1", o.localId);
    await flush();
    expect(calls.filter((c) => c.cmd === "send_message")).toHaveLength(1);
    setUi("drafts", "channel:A-t1", "new draft");
    discard("A-t1", o.localId, true);
    expect(box()).toHaveLength(1);
    setUi("drafts", "channel:A-t1", "");
    discard("A-t1", o.localId, true);
    expect(ui.drafts["channel:A-t1"]).toBe("same");
    expect(box()).toEqual([]);
  });
}

test("核对不把最新页拼接到跳转历史片段", async () => {
  await selectGuild("A");
  auto.send_message = fail("uncertain");
  send(T1, "same");
  await flush();
  const o = box()[0];
  setSession("messages", "A-t1", [{ id: "old", author: "u", type: 1, content: "old", createAt: 1, time: "", short: "" }]);
  setSession("history", "A-t1", { end: false, loading: false, failed: false, newer: true });
  auto.messages = () => pg([m("latest", Date.now())], false);
  await verify("A-t1", o.localId);
  expect(ids("A-t1")).toEqual(["old"]);
  expect(session.history["A-t1"].newer).toBe(true);
  expect(box()[0].status).toBe("uncertain");
});

test("未加入 KOOK 语音频道时核对不确定消息不拉取历史并保留语音提示", async () => {
  auto.guild_access = ({ guildId }) => access(guildId, { everyone: VIEW | SEND | CONNECT | (1 << 18) });
  auto.channels = () => [raw("A-voice", "语音频道", 2), raw("A-t1", "综合", 1)];
  auto.voice_join = () => 92;

  await selectGuild("A");
  await enterVoice("A-voice");
  ev(92, { type: "state", phase: "connected" }, "A-voice");
  await selectChannel("A-voice");

  auto.send_message = fail("uncertain");
  expect(submit(ui.target, "语音房未确认")).toBe(true);
  await flush();
  const o = session.outbox["A-voice"]?.[0];
  expect(o?.status).toBe("uncertain");

  await vs.leaveVoice();
  setSession("history", "A-voice", { end: false, loading: false, failed: false, newer: true });
  calls.length = 0;

  await verify("A-voice", o!.localId);
  expect(calls.some((c) => c.cmd === "messages" && c.args.channelId === "A-voice")).toBe(false);
  expect(session.outbox["A-voice"]?.[0]).toMatchObject({
    localId: o!.localId,
    status: "uncertain",
    error: SEND_BLOCK_TEXT.voice,
  });

  setSession("history", "A-voice", { end: false, loading: false, failed: false, newer: false });
  calls.length = 0;

  await verify("A-voice", o!.localId);
  expect(calls.some((c) => c.cmd === "messages" && c.args.channelId === "A-voice")).toBe(false);
  expect(session.outbox["A-voice"]?.[0]).toMatchObject({
    localId: o!.localId,
    status: "uncertain",
    error: SEND_BLOCK_TEXT.voice,
  });
});
