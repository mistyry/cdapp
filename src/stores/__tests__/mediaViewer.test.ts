import { beforeEach, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import {
  activeAudioId,
  buildKmdMediaSlots,
  claimActiveAudio,
  closeViewer,
  collectChannelMedia,
  collectMessageMedia,
  currentViewerItem,
  openChannelMedia,
  openViewer,
  pauseActiveAudio,
  releaseActiveAudio,
  setViewerIndex,
  stepViewer,
  viewer,
} from "../mediaViewer";
import { parse as parseKmd, type Inline } from "../../lib/kmarkdown";
import type { Message } from "../types";

beforeEach(() => {
  closeViewer();
  pauseActiveAudio();
});

test("媒体查看器打开、切项、边界钳制与关闭状态一致", () => {
  expect(openViewer([])).toBe(false);
  expect(viewer.open).toBe(false);

  expect(openViewer([
    { kind: "image", src: "https://img.kookapp.cn/assets/a.png" },
    { kind: "image", src: "" },
    { kind: "video", src: "https://img.kookapp.cn/assets/v.mp4" },
  ], 5)).toBe(true);
  expect(viewer.open).toBe(true);
  expect(viewer.items.length).toBe(2);
  expect(viewer.index).toBe(1);
  expect(currentViewerItem()?.kind).toBe("video");

  expect(stepViewer(1)).toBe(false);
  expect(stepViewer(-1)).toBe(true);
  expect(viewer.index).toBe(0);
  expect(stepViewer(-1)).toBe(false);
  expect(setViewerIndex(1)).toBe(true);
  expect(setViewerIndex(1)).toBe(false);

  closeViewer();
  expect(viewer.open).toBe(false);
  expect(viewer.items.length).toBe(0);
  expect(currentViewerItem()).toBeNull();
});

test("音频播放互斥且打开或切换到视频查看器时自动暂停活跃音频", () => {
  let pausedA = 0;
  let pausedB = 0;
  claimActiveAudio("a1", () => { pausedA++; });
  expect(activeAudioId()).toBe("a1");

  claimActiveAudio("a2", () => { pausedB++; });
  expect(pausedA).toBe(1);
  expect(pausedB).toBe(0);
  expect(activeAudioId()).toBe("a2");

  releaseActiveAudio("a1");
  expect(activeAudioId()).toBe("a2");

  openViewer([
    { kind: "image", src: "https://img.kookapp.cn/assets/a.png" },
    { kind: "video", src: "https://img.kookapp.cn/assets/v.mp4" },
  ], 0);
  expect(pausedB).toBe(0);

  stepViewer(1);
  expect(pausedB).toBe(1);
  expect(activeAudioId()).toBeNull();

  let pausedC = 0;
  claimActiveAudio("a3", () => { pausedC++; });
  openViewer([{ kind: "video", src: "https://img.kookapp.cn/assets/v.mp4" }], 0);
  expect(pausedC).toBe(1);
  expect(activeAudioId()).toBeNull();
});

test("collectMessageMedia 与 openChannelMedia 覆盖单图、视频、OOPZ 多图与卡片宫格", () => {
  const cardContent = JSON.stringify([{
    type: "card",
    size: "sm",
    theme: "primary",
    modules: [
      {
        type: "section",
        mode: "right",
        text: { type: "plain-text", content: "简介" },
        accessory: { type: "image", src: "https://img.kookapp.cn/assets/thumb.png", size: "sm" },
      },
      {
        type: "image-group",
        elements: [
          { type: "image", src: "https://img.kookapp.cn/assets/g1.png", alt: "图1" },
          { type: "image", src: "https://img.kookapp.cn/assets/g2.png", alt: "图2" },
        ],
      },
      { type: "video", title: "演示视频", src: "https://img.kookapp.cn/assets/card.mp4" },
    ],
  }]);
  const msgs: Message[] = [
    {
      id: "m1",
      author: "u1",
      createAt: 1,
      time: "",
      short: "",
      type: 2,
      content: "https://img.kookapp.cn/assets/2026-08/11/oMxOws0n0A0ls0cs.png",
      attachment: { name: "photo.png", url: "https://img.kookapp.cn/assets/2026-08/11/oMxOws0n0A0ls0cs.png", size: 2048, width: 784, height: 460 },
    },
    {
      id: "m2",
      author: "u1",
      createAt: 2,
      time: "",
      short: "",
      type: 1,
      platform: "oopz",
      content: "![IMAGEw100h50](k1) 文本 ![IMAGEw200h100](k2)",
      oopzAttachments: [
        { fileKey: "k1", url: "https://imimagecdn.oopz.cn/im/1.webp", attachmentType: "IMAGE", width: 100, height: 50 },
        { fileKey: "k2", url: "https://imimagecdn.oopz.cn/im/2.webp", attachmentType: "IMAGE", width: 200, height: 100 },
      ],
    },
    {
      id: "m3",
      author: "u1",
      createAt: 3,
      time: "",
      short: "",
      type: 10,
      content: cardContent,
    },
  ];
  expect(collectMessageMedia(msgs[0])).toHaveLength(1);
  expect(collectMessageMedia(msgs[1]).map((x) => x.src)).toEqual([
    "https://imimagecdn.oopz.cn/im/1.webp",
    "https://imimagecdn.oopz.cn/im/2.webp",
  ]);
  expect(collectMessageMedia(msgs[2]).map((x) => `${x.kind}:${x.slot}`)).toEqual([
    "image:card-0-0-acc",
    "image:card-0-1-0",
    "image:card-0-1-1",
    "video:card-0-2",
  ]);

  const all = collectChannelMedia(msgs);
  expect(all).toHaveLength(7);

  expect(openChannelMedia(msgs, {
    msgId: "m3",
    slot: "card-0-1-1",
    fallback: { kind: "image", src: "https://img.kookapp.cn/assets/g2.png" },
  })).toBe(true);
  expect(viewer.items).toHaveLength(7);
  expect(viewer.index).toBe(5);
  expect(currentViewerItem()?.src).toBe("https://img.kookapp.cn/assets/g2.png");
});

test("媒体组件源码不包含原生 video/audio controls、顶层 dialog 与原生 title 提示", () => {
  const mediaFiles = [
    "src/components/message/MediaView.tsx",
    "src/components/message/AudioBar.tsx",
    "src/components/message/CardView.tsx",
    "src/components/media/VideoViewer.tsx",
    "src/components/media/VideoControls.tsx",
  ];
  for (const rel of mediaFiles) {
    const src = readFileSync(resolve(process.cwd(), rel), "utf8");
    expect(/<(?:video|audio)\b[^>]*\bcontrols\b/i.test(src)).toBe(false);
  }
  const viewerFiles = [
    "src/components/media/MediaViewer.tsx",
    "src/components/media/ImageViewer.tsx",
    "src/components/media/VideoControls.tsx",
  ];
  for (const rel of viewerFiles) {
    const src = readFileSync(resolve(process.cwd(), rel), "utf8");
    expect(/\btitle=/.test(src)).toBe(false);
  }
  const mvSrc = readFileSync(resolve(process.cwd(), "src/components/media/MediaViewer.tsx"), "utf8");
  expect(/<dialog\b/.test(mvSrc)).toBe(false);
  expect(/showModal\(/.test(mvSrc)).toBe(false);

  const mediaViewSrc = readFileSync(resolve(process.cwd(), "src/components/message/MediaView.tsx"), "utf8");
  expect(mediaViewSrc.includes('width: `min(')).toBe(false);
  expect(mediaViewSrc.includes('"max-width": "100%"')).toBe(true);

  const vidViewerSrc = readFileSync(resolve(process.cwd(), "src/components/media/VideoViewer.tsx"), "utf8");
  expect(vidViewerSrc.includes('closest("dialog[open]")')).toBe(true);
  expect(vidViewerSrc.includes('closest(".media-viewer button, .media-viewer a")')).toBe(true);

  const imgViewerSrc = readFileSync(resolve(process.cwd(), "src/components/media/ImageViewer.tsx"), "utf8");
  expect(imgViewerSrc.includes('closest("dialog[open]")')).toBe(true);

  const vidCtrlSrc = readFileSync(resolve(process.cwd(), "src/components/media/VideoControls.tsx"), "utf8");
  expect(/if \(e\.key === "Tab"\) \{\s*closeRateMenu\(true\);/.test(vidCtrlSrc)).toBe(true);
});

test("同消息重复图片与贴纸按 slot 精确定位且支持相邻同 src 切换", () => {
  const msg: Message = {
    id: "dup1",
    author: "u1",
    createAt: 10,
    time: "",
    short: "",
    type: 1,
    platform: "oopz",
    content: "![IMAGEw320h240](k1) 文本 ![IMAGEw320h240](k1) ![STICKER](s1) ![STICKER](s1)",
    oopzAttachments: [
      { fileKey: "k1", url: "https://imimagecdn.oopz.cn/im/same.webp", attachmentType: "IMAGE" },
    ],
    oopzStickers: {
      s1: { id: "s1", url: "https://stickercdn.oopz.cn/st/1.webp", name: "贴纸1", width: 120, height: 120 },
    },
  };
  const blocks = parseKmd(msg.content, { oopz: true });
  const slots = buildKmdMediaSlots(blocks, msg.oopzAttachments, msg.oopzStickers);
  const inlineMedia: Inline[] = [];
  for (const b of blocks) {
    if (b.t === "p") {
      for (const n of b.c) if (n.t === "img" || n.t === "sticker") inlineMedia.push(n);
    }
  }
  expect(inlineMedia.map((n) => slots.get(n))).toEqual(["kmd-0", "kmd-1", "kmd-2", "kmd-3"]);

  const items = collectMessageMedia(msg);
  expect(items.map((x) => x.slot)).toEqual(["kmd-0", "kmd-1", "kmd-2", "kmd-3"]);
  expect(items[0].width).toBe(320);
  expect(items[0].height).toBe(240);

  expect(openChannelMedia([msg], {
    msgId: "dup1",
    slot: slots.get(inlineMedia[1]),
    fallback: { kind: "image", src: "https://imimagecdn.oopz.cn/im/same.webp" },
  })).toBe(true);
  expect(viewer.index).toBe(1);
  expect(currentViewerItem()?.slot).toBe("kmd-1");

  expect(stepViewer(-1)).toBe(true);
  expect(viewer.index).toBe(0);
  expect(currentViewerItem()?.src).toBe("https://imimagecdn.oopz.cn/im/same.webp");
  expect(currentViewerItem()?.slot).toBe("kmd-0");
});

test("剧透节点内图片不进入频道翻页列表但点击已展开图可兜底独立打开", () => {
  const msg: Message = {
    id: "sp1",
    author: "u1",
    createAt: 11,
    time: "",
    short: "",
    type: 1,
    platform: "oopz",
    content: "![IMAGEw100h80](k1) (spl)![IMAGEw200h160](k2)(spl) ![IMAGEw300h200](k3)",
    oopzAttachments: [
      { fileKey: "k1", url: "https://imimagecdn.oopz.cn/im/a.webp", attachmentType: "IMAGE" },
      { fileKey: "k2", url: "https://imimagecdn.oopz.cn/im/secret.webp", attachmentType: "IMAGE" },
      { fileKey: "k3", url: "https://imimagecdn.oopz.cn/im/b.webp", attachmentType: "IMAGE" },
    ],
  };
  const blocks = parseKmd(msg.content, { oopz: true });
  const slots = buildKmdMediaSlots(blocks, msg.oopzAttachments);
  const items = collectMessageMedia(msg);
  expect(items.map((x) => `${x.slot}:${x.src}`)).toEqual([
    "kmd-0:https://imimagecdn.oopz.cn/im/a.webp",
    "kmd-1:https://imimagecdn.oopz.cn/im/b.webp",
  ]);
  expect(items[0].width).toBe(100);
  expect(items[0].height).toBe(80);
  expect(items[1].width).toBe(300);
  expect(items[1].height).toBe(200);

  const p0 = blocks[0];
  expect(p0?.t).toBe("p");
  if (p0?.t === "p") {
    const spl = p0.c.find((n) => n.t === "spl");
    expect(spl?.t).toBe("spl");
    if (spl?.t === "spl") {
      const hiddenImg = spl.c.find((n) => n.t === "img");
      expect(hiddenImg).toBeDefined();
      expect(slots.get(hiddenImg!)).toBeUndefined();
    }
    const visibleImgs = p0.c.filter((n) => n.t === "img");
    expect(visibleImgs.map((n) => slots.get(n))).toEqual(["kmd-0", "kmd-1"]);
  }

  expect(openChannelMedia([msg], {
    msgId: "sp1",
    fallback: { kind: "image", src: "https://imimagecdn.oopz.cn/im/secret.webp", width: 200, height: 160 },
  })).toBe(true);
  expect(viewer.items).toHaveLength(1);
  expect(currentViewerItem()?.src).toBe("https://imimagecdn.oopz.cn/im/secret.webp");
});
