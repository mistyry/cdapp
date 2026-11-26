import { expect, test } from "bun:test";
import {
  cardPlainText, durationText, formatAudioClock, formatAudioTimes, formatCountdown, isText, itemPlainText, Kind, label,
  parseCards, parseEmbeds, parseInteractRes, parseItemMeta, renderItemMessage, sizeText, toAttachment,
} from "../content";
import type { Names } from "../kmarkdown";

const names: Names = {
  user: (id) => ({ u1: "甲", u2: "乙" } as Record<string, string>)[id],
  role: () => undefined,
  channel: () => undefined,
};

test("KOOK type=12 道具消息按场景解析并在缺失模板时回退", () => {
  expect(isText(Kind.ITEM)).toBe(false);
  const content = JSON.stringify({ type: "item", data: { user_id: "u1", target_id: "u2", item_id: 10001 } });
  const item = parseItemMeta([{
    id: 10001,
    name: "哧溜",
    icon: "https://img.kookapp.cn/assets/item/resources/prpr.png",
    msg_scenarios: {
      AAA: "你 {%i哧溜} 了一口你自己",
      AAB: "%u 独自 {%i哧溜} 了TA自己",
      ABA: "你抱着 %t 来回 {%i哧溜}",
      ABB: "%u 抱着你来回 {%i哧溜}",
      ABC: "%u 抱着 %t 来回 {%i哧溜}",
    },
  }], content);
  expect(item?.icon).toBe("https://img.kookapp.cn/assets/item/resources/prpr.png");
  expect(itemPlainText(content, item, "u1", names)).toBe("你抱着 乙 来回 哧溜");
  expect(itemPlainText(content, item, "u2", names)).toBe("甲 抱着你来回 哧溜");
  expect(itemPlainText(content, item, "u3", names)).toBe("甲 抱着 乙 来回 哧溜");

  const selfContent = JSON.stringify({ type: "item", data: { user_id: "u1", target_id: "u1", item_id: 10001 } });
  expect(itemPlainText(selfContent, item, "u1", names)).toBe("你 哧溜 了一口你自己");
  expect(itemPlainText(selfContent, item, "u2", names)).toBe("甲 独自 哧溜 了TA自己");

  const segs = renderItemMessage(content, item, "u3", names);
  expect(segs).toEqual([
    { t: "user", id: "u1", name: "甲" },
    { t: "text", v: " 抱着 " },
    { t: "user", id: "u2", name: "乙" },
    { t: "text", v: " 来回 " },
    { t: "item", label: "哧溜", icon: "https://img.kookapp.cn/assets/item/resources/prpr.png" },
  ]);

  const httpIconItem = parseItemMeta([{ id: 10001, name: "道具A", icon: "http://evil.test/x.png" }], content);
  expect(httpIconItem?.icon).toBeNull();
  expect(itemPlainText(content, undefined, "u3", names)).toBe("甲 对 乙 使用了 道具");
  expect(itemPlainText("{broken", undefined, "u3", names)).toBe("[道具消息]");
});

test("KOOK 卡片消息解析全部扩展模块且不误触发兜底提示", () => {
  const raw = JSON.stringify([{
    type: "card",
    theme: "primary",
    color: "#45a6f7",
    modules: [
      { type: "header", text: { type: "plain-text", content: "战绩播报" } },
      { type: "divider" },
      {
        type: "section",
        mode: "left",
        text: { type: "kmarkdown", content: "**胜场**" },
        accessory: { type: "image", src: "https://img.kookapp.cn/a.png", size: "sm", circle: true },
      },
      {
        type: "section",
        text: {
          type: "paragraph",
          cols: 3,
          fields: [
            { type: "kmarkdown", content: "**A**" },
            { type: "plain-text", content: "B" },
            { type: "plain-text", content: "C" },
          ],
        },
      },
      {
        type: "context",
        elements: [
          { type: "image", src: "https://img.kookapp.cn/icon.png", alt: "ic" },
          { type: "plain-text", content: "页脚" },
        ],
      },
      { type: "countdown", mode: "hour", startTime: 1000, endTime: 1_900_000_000_000 },
      {
        type: "audio",
        title: "歌名",
        cover: "http://p1.music.126.net/abc/1.jpg",
        src: "http://music.163.com/song/media/outer/url?id=1.mp3",
        duration: 154,
      },
      {
        type: "action-group",
        elements: [
          { type: "button", theme: "primary", click: "link", value: "https://kookapp.cn", text: { type: "plain-text", content: "官网" } },
          { type: "button", theme: "danger", click: "return-val", value: "cmd", text: { type: "plain-text", content: "查询" } },
        ],
      },
      { type: "video", title: "演示", src: "https://img.kookapp.cn/v.mp4" },
    ],
  }]);
  const cards = parseCards(raw)!;
  expect(cards.length).toBe(1);
  expect(cards[0].other).toBe(false);
  expect(cards[0].theme).toBe("primary");
  expect(cards[0].size).toBe("lg");
  expect(cards[0].color).toBe("#45a6f7");
  expect(cards[0].parts.map((p) => p.t)).toEqual([
    "header", "divider", "section", "section", "context", "countdown", "audio", "actions", "video",
  ]);
  const sec0 = cards[0].parts[2];
  expect(sec0.t === "section" && sec0.mode).toBe("left");
  expect(sec0.t === "section" && sec0.accessory).toMatchObject({ t: "image", circle: true, size: "sm" });
  const sec1 = cards[0].parts[3];
  expect(sec1.t === "section" && sec1.fields?.cols).toBe(3);
  const audio = cards[0].parts[6];
  expect(audio).toMatchObject({
    t: "audio",
    cover: "https://p1.music.126.net/abc/1.jpg",
    src: "http://music.163.com/song/media/outer/url?id=1.mp3",
    playUrl: null,
    duration: 154,
  });
  const actions = cards[0].parts[7];
  expect(actions.t === "actions" && actions.buttons[0]).toMatchObject({ click: "link", url: "https://kookapp.cn/" });
  expect(actions.t === "actions" && actions.buttons[1]).toMatchObject({ click: "return-val", url: null });
  expect(cardPlainText(raw, names)).toBe("[卡片消息] 战绩播报");

  expect(formatCountdown("day", 1000, 2000)).toBe("已结束");
  expect(formatCountdown("hour", 7_265_000, 0)).toBe("02:01:05");
  expect(formatCountdown("second", 90_061_000, 0)).toBe("1天 01:01:01");
  expect(formatCountdown("day", 90_060_000, 0)).toBe("1天 01时 01分");
  expect(durationText(154)).toBe("2:34");
});

test("embeds 与 interact_res 校验并过滤非法内容", () => {
  const embeds = parseEmbeds([
    {
      type: "link",
      url: "https://github.com/a/b",
      title: "Repo",
      description: "Desc",
      site_name: "GitHub",
      theme_color: "#1e2327",
      image: "https://img.kookapp.cn/a.png",
    },
    {
      type: "bili-video",
      url: "https://www.bilibili.com/video/BV1xx",
      iframe_path: "https://player.bilibili.com/player.html",
      title: "视频标题",
      pic: "https://img.kaiheila.cn/a.jpg",
      duration: 50,
    },
    {
      type: "card",
      modules: [{
        type: "invite",
        code: "WaBIbS",
        expireTime: Date.now() + 60_000,
        data: { name: "测试服", members_count: "59", online_count: "4", icon: "" },
      }],
    },
    {
      type: "oopz-invite",
      name: "来瓦杯",
      code: "LfIObx",
      status: "INVITE_EXPIRE",
      avatar: "https://areacdn.oopz.cn/a.webp",
      onlineCount: 8,
      memberCount: 28,
      url: "https://oopz.cn/i/LfIObx",
    },
  ])!;
  expect(embeds.length).toBe(4);
  expect(embeds[0]).toMatchObject({ t: "link", siteName: "GitHub", color: "#1e2327" });
  expect(embeds[1]).toMatchObject({ t: "bili-video", title: "视频标题", duration: 50 });
  expect(embeds[2]).toMatchObject({ t: "kook-invite", name: "测试服", url: "https://kook.top/WaBIbS", expired: false });
  expect(embeds[3]).toMatchObject({ t: "oopz-invite", name: "来瓦杯", expired: true });

  expect(parseInteractRes({ result_img: ["ogU9DBkfKa01o01o.png", "OZRoqUtt0K03c03c.webp", "../evil.png", "bad.svg"] })).toEqual([
    "https://img.kookapp.cn/emojis/touzi/ogU9DBkfKa01o01o.png",
    "https://img.kookapp.cn/emojis/touzi/OZRoqUtt0K03c03c.webp",
  ]);
  expect(parseInteractRes({ result_img: ["../evil.png"] })).toBeUndefined();
});

test("贴纸标签、邀请缺省计数、卡片截断、按钮 KMD、仅 accessory section 与数值边界", () => {
  expect(label(Kind.IMAGE, undefined, true)).toBe("[贴纸]");
  expect(label(Kind.IMAGE)).toBe("[图片]");
  expect(sizeText(-100)).toBe("0 B");
  expect(sizeText(Number.NaN)).toBe("0 B");
  expect(toAttachment({ name: "a.bin", url: "https://a.com/a.bin", size: -5 })?.size).toBe(0);

  const voiceInv = parseEmbeds([{
    type: "invite",
    code: "Abc123",
    data: { type: "voice", name: "测试服", channel_name: "大厅语音", online_count: 0, members_count: 0 },
  }])!;
  expect(voiceInv[0]).toMatchObject({ t: "kook-invite", name: "测试服", channelName: "大厅语音" });
  expect(voiceInv[0].t === "kook-invite" && voiceInv[0].onlineCount).toBeUndefined();
  expect(voiceInv[0].t === "kook-invite" && voiceInv[0].memberCount).toBeUndefined();

  const missingInv = parseEmbeds([{ type: "invite", code: "Xyz789", data: { name: "无数字服" } }])!;
  expect(missingInv[0].t === "kook-invite" && missingInv[0].onlineCount).toBeUndefined();
  expect(missingInv[0].t === "kook-invite" && missingInv[0].memberCount).toBeUndefined();

  const manyMods = JSON.stringify([{
    type: "card",
    modules: Array.from({ length: 55 }, (_, i) => ({ type: "section", text: { type: "plain-text", content: `m${i}` } })),
  }]);
  const parsedMany = parseCards(manyMods)!;
  expect(parsedMany[0].parts.length).toBe(50);
  expect(parsedMany[0].other).toBe(true);

  const elevenCards = JSON.stringify(
    Array.from({ length: 11 }, (_, i) => ({ type: "card", modules: [{ type: "header", text: { type: "plain-text", content: `c${i}` } }] })),
  );
  const parsedEleven = parseCards(elevenCards)!;
  expect(parsedEleven.length).toBe(10);
  expect(parsedEleven[9].other).toBe(true);

  const specialCard = JSON.stringify([{
    type: "card",
    modules: [
      { type: "header", text: { type: "kmarkdown", content: "   " } },
      { type: "section", text: { type: "plain-text", content: "有效标题" } },
      { type: "section", mode: "right", accessory: { type: "button", theme: "primary", click: "link", value: "https://kookapp.cn", text: { type: "kmarkdown", content: "**点我**" } } },
      { type: "file", title: "f.zip", src: "https://a.com/f.zip", size: -99 },
    ],
  }]);
  const parsedSpecial = parseCards(specialCard)!;
  expect(parsedSpecial[0].other).toBe(false);
  expect(parsedSpecial[0].parts[2]).toMatchObject({ t: "section", accessory: { t: "button", text: "**点我**", kmd: true } });
  expect(parsedSpecial[0].parts[3]).toMatchObject({ t: "file", size: 0 });
  expect(cardPlainText(specialCard, names)).toBe("[文件] f.zip");

  const skipEmptyCard = JSON.stringify([{
    type: "card",
    modules: [
      { type: "header", text: { type: "kmarkdown", content: "  " } },
      { type: "section", text: { type: "plain-text", content: "正文第二段" } },
    ],
  }]);
  expect(cardPlainText(skipEmptyCard, names)).toBe("[卡片消息] 正文第二段");

  const itemContent = JSON.stringify({ type: "item", data: { user_id: "u-missing", target_id: "u2", item_id: 10001 } });
  const segs = renderItemMessage(itemContent, { id: "10001", name: "锤", icon: null }, "u3", names, "发送者兜底名");
  expect(segs[0]).toEqual({ t: "user", id: "u-missing", name: "发送者兜底名" });

  const groupedCard = JSON.stringify([{
    type: "card",
    size: "sm",
    theme: "info",
    modules: [
      {
        type: "container",
        elements: [{ type: "image", src: "https://img.kookapp.cn/assets/single.png", alt: "大图" }],
      },
      {
        type: "image-group",
        elements: [
          { type: "image", src: "https://img.kookapp.cn/assets/g1.png", alt: "一" },
          { type: "image", src: "https://img.kookapp.cn/assets/g2.png", alt: "二" },
          { type: "image", src: "http://evil.test/skip.png", alt: "跳过" },
        ],
      },
      {
        type: "video",
        title: "短片",
        src: "https://img.kookapp.cn/assets/clip.mp4",
        cover: "https://img.kookapp.cn/assets/poster.jpg",
        width: 1280,
        height: 720,
        duration: 12,
      },
    ],
  }]);
  const parsedGroup = parseCards(groupedCard)!;
  expect(parsedGroup[0].size).toBe("sm");
  expect(parsedGroup[0].other).toBe(false);
  expect(parsedGroup[0].parts[0]).toEqual({ t: "image", src: "https://img.kookapp.cn/assets/single.png", alt: "大图" });
  expect(parsedGroup[0].parts[1]).toEqual({
    t: "image-group",
    images: [
      { src: "https://img.kookapp.cn/assets/g1.png", alt: "一" },
      { src: "https://img.kookapp.cn/assets/g2.png", alt: "二" },
    ],
  });
  expect(parsedGroup[0].parts[2]).toMatchObject({
    t: "video",
    title: "短片",
    poster: "https://img.kookapp.cn/assets/poster.jpg",
    width: 1280,
    height: 720,
    duration: 12,
  });
  expect(cardPlainText(groupedCard, names)).toBe("[视频] 短片");
});

test("formatAudioClock 与 formatAudioTimes 保持起播零秒与末尾时长对齐", () => {
  expect(formatAudioClock(0)).toBe("0:00");
  expect(formatAudioClock(-3)).toBe("0:00");
  expect(formatAudioClock(Number.NaN)).toBe("0:00");
  expect(formatAudioClock(0.58, true)).toBe("0:01");
  expect(formatAudioClock(0.58, false)).toBe("0:00");
  expect(formatAudioClock(3665.2, true)).toBe("1:01:05");

  expect(formatAudioTimes(0, 0.872)).toEqual({ current: "0:00", total: "0:01" });
  expect(formatAudioTimes(0, 0.03)).toEqual({ current: "0:00", total: "0:01" });
  expect(formatAudioTimes(0.4, 0.872)).toEqual({ current: "0:00", total: "0:01" });
  expect(formatAudioTimes(0.872, 0.872)).toEqual({ current: "0:01", total: "0:01" });
  expect(formatAudioTimes(0.83, 0.872)).toEqual({ current: "0:01", total: "0:01" });
  expect(formatAudioTimes(0.4, 0.872, true)).toEqual({ current: "0:01", total: "0:01" });
  expect(formatAudioTimes(4.6, 4.6)).toEqual({ current: "0:05", total: "0:05" });
  expect(formatAudioTimes(2.3, 4.6)).toEqual({ current: "0:02", total: "0:05" });
  expect(formatAudioTimes(0, 0)).toEqual({ current: "0:00", total: "--:--" });
  expect(formatAudioTimes(3665.2, 3665.2)).toEqual({ current: "1:01:05", total: "1:01:05" });
});
