import { beforeAll, beforeEach, expect, test } from "bun:test";
import { auto, installSessionMocks, pg, resetKookSession } from "./helpers/sessionFixture";

installSessionMocks();

const { session, setSession, selectGuild, selectChannel, logout, onEvent, plainContent, canEdit, editMessage } = await import("../session");
const { onUpdated } = await import("../session/edit");
const { remember } = await import("../session/convert");
const { claimActiveAudio, openViewer, viewer } = await import("../mediaViewer");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

test("rememberRefs 优先使用服务器昵称，历史与网关透传道具、互动表情、embeds 与 OOPZ 媒体字段", async () => {
  const itemContent = JSON.stringify({ type: "item", data: { user_id: "u1", target_id: "u2", item_id: 10001 } });
  const itemPart = [{
    id: 10001,
    name: "哧溜",
    icon: "https://img.kookapp.cn/assets/item/resources/prpr.png",
    msg_scenarios: { ABC: "%u 抱着 %t 来回 {%i哧溜}" },
  }];
  auto.messages = () => pg([
    {
      id: "m-item",
      rong_id: "m-item",
      type: 12,
      content: itemContent,
      create_at: 10,
      author: { id: "u1", username: "甲原名", nickname: "甲昵称" },
      kmarkdown: {
        mention_part: [{ id: "u2", username: "乙原名", nickname: "乙服昵称" }],
        item_part: itemPart,
      },
      quote: {
        rong_id: "q-item",
        type: 12,
        content: itemContent,
        author: { id: "u1", username: "甲原名", nickname: "甲昵称" },
        kmarkdown: { item_part: itemPart },
      },
    },
    {
      id: "m-dice",
      rong_id: "m-dice",
      type: 9,
      content: "(emj)一颗骰子(emj)[0/24677/OaRgXkJ8gB0a00a0]",
      create_at: 20,
      author: { id: "u1", username: "甲原名" },
      interact_res: { result_img: ["ogU9DBkfKa01o01o.png"] },
      embeds: [{ type: "bili-video", url: "https://www.bilibili.com/video/BV1xx", title: "测试视频", duration: 30 }],
    },
    {
      id: "m-oopz",
      rong_id: "m-oopz",
      platform: "oopz",
      type: 2,
      content: "https://stickercdn.oopz.cn/im/s.webp",
      sticker: true,
      create_at: 30,
      author: { id: "bot1", username: "OOPZ 助手", bot: true, is_sys: false },
      oopzAttachments: [{ fileKey: "/im/s.webp", url: "https://stickercdn.oopz.cn/im/s.webp", attachmentType: "STICKER" }],
      oopzStickers: { "024": { id: "024", name: "布", url: "https://resourcecdn.oopz.cn/official_sticker/paper.webp" } },
      embeds: [{ type: "oopz-invite", name: "来瓦杯", code: "LfIObx", status: "INVITE_NORMAL", url: "https://oopz.cn/i/LfIObx" }],
    },
  ]);

  await selectGuild("A");
  const list = session.messages["A-t1"];
  expect(session.users["u2"]?.name).toBe("乙服昵称");
  expect(list[0].item?.name).toBe("哧溜");
  expect(list[0].quote?.text).toBe("甲昵称 抱着 乙服昵称 来回 哧溜");
  expect(plainContent(12, itemContent, undefined, list[0].item)).toBe("甲昵称 抱着 乙服昵称 来回 哧溜");

  expect(list[1].interactImgs).toEqual(["https://img.kookapp.cn/emojis/touzi/ogU9DBkfKa01o01o.png"]);
  expect(list[1].embeds?.[0]).toMatchObject({ t: "bili-video", title: "测试视频" });

  expect(list[2].sticker).toBe(true);
  expect(list[2].bot).toBe(true);
  expect(list[2].system).toBeUndefined();
  expect(list[2].oopzStickers?.["024"]?.name).toBe("布");
  expect(list[2].embeds?.[0]).toMatchObject({ t: "oopz-invite", name: "来瓦杯" });

  onEvent({
    platform: "oopz",
    channelType: "GROUP",
    type: "CHANNEL_MSG",
    toUserId: "A-t1",
    msgId: "gw-1",
    msgTimestamp: 40,
    fromUserId: "bot1",
    content: { type: 1, content: "(met)u3(met) hi" },
    extra: {
      type: 1,
      author: { id: "bot1", username: "OOPZ 助手", bot: true, is_sys: false },
      kmarkdown: { mention_part: [{ id: "u3", username: "丙原名", nickname: "丙昵称" }] },
      embeds: [{ type: "oopz-invite", name: "域A", code: "Abc123", status: "INVITE_NORMAL", url: "https://oopz.cn/i/Abc123" }],
      oopzAttachments: [{ fileKey: "/im/x.webp", url: "https://imimagecdn.oopz.cn/im/x.webp", attachmentType: "IMAGE" }],
    },
  });
  const live = session.messages["A-t1"].find((x) => x.id === "gw-1")!;
  expect(session.users["u3"]?.name).toBe("丙昵称");
  expect(live.bot).toBe(true);
  expect(live.system).toBeUndefined();
  expect(live.embeds?.[0]).toMatchObject({ t: "oopz-invite", name: "域A" });
  expect(live.oopzAttachments?.length).toBe(1);

  expect(list[0].quote?.item?.name).toBe("哧溜");
  expect(plainContent(2, "https://stickercdn.oopz.cn/im/s.webp", undefined, undefined, { sticker: true })).toBe("[贴纸]");
  expect(plainContent(1, "![IMAGEw10h10](k1) 哈 \u{10320f}", undefined, undefined, { oopz: true })).toBe("[图片] 哈 [狗头]");
});

test("canEdit 禁止含 OOPZ 媒体/贴纸或互动表情消息，onUpdated 刷新 embeds，remember 升级占位用户且网关防 NaN 类型", async () => {
  auto.messages = () => pg([]);
  await selectGuild("A");
  const meId = session.me!.id;
  const base = { id: "m1", author: meId, createAt: 1, time: "", short: "", type: 1, content: "hello" };
  expect(canEdit("A-t1", base)).toBe(true);
  expect(canEdit("A-t1", { ...base, oopzAttachments: [{ fileKey: "k", url: "https://a/x.png", attachmentType: "IMAGE" }] })).toBe(false);
  expect(canEdit("A-t1", { ...base, oopzStickers: { "024": { id: "024", name: "布", url: "https://a/s.webp" } } })).toBe(false);
  expect(canEdit("A-t1", { ...base, interactImgs: ["https://img.kookapp.cn/emojis/touzi/a.png"] })).toBe(false);
  expect(canEdit("A-t1", { ...base, platform: "oopz", content: "![IMAGEw10h10](k1) hi" })).toBe(false);
  expect(canEdit("A-t1", { ...base, platform: "oopz", content: "![STICKER]('024')" })).toBe(false);
  expect(canEdit("A-t1", { ...base, platform: "kook", content: "![IMAGEw10h10](k1)" })).toBe(true);
  expect(canEdit("A-t1", { ...base, content: "![STICKER]('024')" })).toBe(true);

  onEvent({
    platform: "oopz",
    channelType: "GROUP",
    type: "CHANNEL_MSG",
    toUserId: "A-t1",
    msgId: "gw-edit",
    msgTimestamp: 50,
    fromUserId: "stranger12345678",
    content: { type: 1, content: "旧正文" },
    extra: {
      type: 1,
      author: { id: "stranger12345678", username: "stranger", nickname: "stranger", avatar: "" },
      embeds: [{ type: "oopz-invite", name: "旧域", code: "Old123", status: "INVITE_NORMAL", url: "https://oopz.cn/i/Old123" }],
    },
  });
  expect(session.users["stranger12345678"]?.name).toBe("stranger");
  remember({ id: "stranger12345678", name: "真实昵称", avatar: "https://cdn.oopz.cn/a.png", online: true });
  expect(session.users["stranger12345678"]?.name).toBe("真实昵称");
  expect(session.users["stranger12345678"]?.avatar).toBe("https://cdn.oopz.cn/a.png");

  onUpdated("A-t1", "gw-edit", { content: "新正文", updated_at: 60 });
  const edited = session.messages["A-t1"].find((m) => m.id === "gw-edit")!;
  expect(edited.content).toBe("新正文");
  expect(edited.embeds).toBeUndefined();

  onUpdated("A-t1", "gw-edit", {
    content: "再编辑",
    updated_at: 70,
    embeds: [{ type: "oopz-invite", name: "新域", code: "New123", status: "INVITE_NORMAL", url: "https://oopz.cn/i/New123" }],
    oopzStickers: { "024": { id: "024", name: "布", url: "https://resourcecdn.oopz.cn/official_sticker/paper.webp" } },
  });
  expect(edited.embeds?.[0]).toMatchObject({ t: "oopz-invite", name: "新域" });
  expect(edited.oopzStickers?.["024"]?.name).toBe("布");

  onEvent({
    channelType: "GROUP",
    type: "CHANNEL_MSG",
    toUserId: "A-t1",
    msgId: "gw-img-fallback",
    msgTimestamp: 80,
    fromUserId: meId,
    content: { type: 2, content: "" },
    extra: { type: 2, attachments: { url: "https://img.kookapp.cn/a.png" } },
  });
  expect(session.messages["A-t1"].find((m) => m.id === "gw-img-fallback")?.content).toBe("https://img.kookapp.cn/a.png");

  onEvent({
    channelType: "GROUP",
    type: "CHANNEL_MSG",
    toUserId: "A-t1",
    msgId: "gw-nonnum",
    msgTimestamp: 90,
    fromUserId: meId,
    content: JSON.stringify({ type: "item", content: "fallback" }),
    extra: {},
  });
  const nonNum = session.messages["A-t1"].find((m) => m.id === "gw-nonnum")!;
  expect(Number.isFinite(nonNum.type)).toBe(true);
  expect(nonNum.type).toBe(1);

  setSession("messages", "dm:c-dm", []);
  onEvent({
    channelType: "PERSON",
    type: "PRIVATE_MSG",
    msgId: "dm-nonnum",
    msgTimestamp: 95,
    fromUserId: "u-dm",
    content: "raw string dm",
    extra: { code: "c-dm", author: { id: "u-dm", username: "私信友", avatar: "https://a/u.png" }, quote: { type: 2, sticker: true, content: "https://stickercdn.oopz.cn/s.webp", author: { id: "u-dm", username: "私信友" } } },
  });
  const dmMsg = session.messages["dm:c-dm"]?.find((m) => m.id === "dm-nonnum")!;
  expect(dmMsg.content).toBe("raw string dm");
  expect(dmMsg.name).toBe("私信友");
  expect(dmMsg.avatar).toBe("https://a/u.png");
  expect(dmMsg.quote?.text).toBe("[贴纸]");
  expect(dmMsg.quote?.sticker).toBe(true);
});

test("本端编辑清理旧 embeds 且失败可回滚，机器人占位名升级与历史文件卡片提升", async () => {
  const cardJson = JSON.stringify([{ type: "card", modules: [{ type: "file", title: "doc.zip", src: "https://a.com/doc.zip", size: 42 }] }]);
  auto.messages = () => pg([
    {
      id: "m-self-embed",
      rong_id: "m-self-embed",
      type: 1,
      content: "旧链接 https://example.com",
      create_at: 10,
      author: { id: "me", username: "me" },
      embeds: [{ type: "link", url: "https://example.com", title: "旧标题", description: "", site_name: "Ex" }],
    },
    {
      id: "m-file-card",
      rong_id: "m-file-card",
      type: 4,
      content: cardJson,
      create_at: 20,
      author: { id: "bot-no-av", username: "机器人", avatar: "", bot: true },
    },
    {
      id: "m-plain-file",
      rong_id: "m-plain-file",
      type: 4,
      content: "https://a.com/raw.bin",
      create_at: 30,
      author: { id: "real-bot-name", username: "机器人", avatar: "https://a.com/av.png" },
      attachments: { name: "raw.bin", url: "https://a.com/raw.bin", size: 12 },
    },
  ]);

  await selectGuild("A");
  const list = session.messages["A-t1"];
  expect(list[1].type).toBe(10);
  expect(list[2].type).toBe(4);

  expect(session.users["bot-no-av"]?.name).toBe("机器人");
  remember({ id: "bot-no-av", name: "值班机器人", avatar: undefined, online: true });
  expect(session.users["bot-no-av"]?.name).toBe("值班机器人");

  expect(session.users["real-bot-name"]?.name).toBe("机器人");
  remember({ id: "real-bot-name", name: "其它名字", avatar: undefined, online: true });
  expect(session.users["real-bot-name"]?.name).toBe("机器人");

  auto.update_message = () => { throw { kind: "rejected", message: "fail" }; };
  expect(await editMessage("A-t1", "m-self-embed", "改为纯文本")).toBe(false);
  expect(list[0].content).toBe("旧链接 https://example.com");
  expect(list[0].embeds?.[0]).toMatchObject({ t: "link", title: "旧标题" });

  auto.update_message = () => null;
  expect(await editMessage("A-t1", "m-self-embed", "改为纯文本")).toBe(true);
  expect(list[0].content).toBe("改为纯文本");
  expect(list[0].embeds).toBeUndefined();

  onUpdated("A-t1", "m-self-embed", { content: "改为纯文本", updated_at: 999 });
  expect(list[0].embeds).toBeUndefined();
});

test("Kind.IMAGE 保留附件尺寸元数据且切频道自动关闭查看器并暂停音频", async () => {
  auto.messages = () => pg([
    {
      id: "m-img-meta",
      rong_id: "m-img-meta",
      type: 2,
      content: "https://img.kookapp.cn/assets/2026-08/11/oMxOws0n0A0ls0cs.png",
      create_at: 10,
      author: { id: "u1", username: "甲" },
      attachments: {
        name: "shot.png",
        url: "https://img.kookapp.cn/assets/2026-08/11/oMxOws0n0A0ls0cs.png",
        size: 12345,
        width: 784,
        height: 460,
      },
    },
  ]);

  await selectGuild("A");
  const imgMsg = session.messages["A-t1"][0];
  expect(imgMsg.attachment).toMatchObject({ name: "shot.png", size: 12345, width: 784, height: 460 });
  expect(plainContent(imgMsg.type, imgMsg.content, imgMsg.attachment)).toBe("[图片]");

  onEvent({
    channelType: "GROUP",
    type: "CHANNEL_MSG",
    toUserId: "A-t1",
    msgId: "gw-img-meta",
    msgTimestamp: 20,
    fromUserId: "u1",
    content: { type: 2, content: "https://img.kookapp.cn/assets/a.png" },
    extra: {
      type: 2,
      attachments: { name: "gw.png", url: "https://img.kookapp.cn/assets/a.png", size: 512, width: 320, height: 240 },
    },
  });
  const liveImg = session.messages["A-t1"].find((m) => m.id === "gw-img-meta")!;
  expect(liveImg.attachment).toMatchObject({ name: "gw.png", size: 512, width: 320, height: 240 });

  let audioPaused = 0;
  claimActiveAudio("chat-audio", () => { audioPaused++; });
  openViewer([{ kind: "image", src: "https://img.kookapp.cn/assets/a.png" }], 0);
  expect(viewer.open).toBe(true);

  await selectChannel("A-t2");
  expect(viewer.open).toBe(false);
  expect(audioPaused).toBe(1);
});
