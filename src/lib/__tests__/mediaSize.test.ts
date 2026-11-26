import { expect, test } from "bun:test";
import {
  fitCardImageSize,
  fitImageSize,
  fitStickerSize,
  fitVideoSize,
  parseKookUrlSize,
  resolveMediaSize,
} from "../mediaSize";

test("parseKookUrlSize 解析合法 KOOK 图片尺寸并剥离 query 与后缀", () => {
  expect(parseKookUrlSize("https://img.kookapp.cn/assets/2026-08/11/oMxOws0n0A0ls0cs.png/preview")).toEqual({
    width: 784,
    height: 460,
  });
  expect(parseKookUrlSize("https://img.kookapp.cn/assets/2026-10/24/2SPms3mK520f608w.gif/ld")).toEqual({
    width: 546,
    height: 320,
  });
  expect(parseKookUrlSize("https://img.kaiheila.cn/attachments/2022-11/20/SpkJY77ptj0dw0dw.jpeg?x-oss-process=style/ld")).toEqual({
    width: 500,
    height: 500,
  });
  expect(parseKookUrlSize("https://img.kookapp.cn/emojis/touzi/OZRoqUtt0K03c03c.webp")).toEqual({
    width: 120,
    height: 120,
  });
  expect(parseKookUrlSize("https://img.kookapp.cn/assets/item/resources/OIP-C-ITQMtGjT1207u07u.png")).toEqual({
    width: 282,
    height: 282,
  });
});

test("parseKookUrlSize 拒绝非 KOOK 域名、普通文件名、MD5 与超界尺寸", () => {
  expect(parseKookUrlSize("")).toBeNull();
  expect(parseKookUrlSize(null)).toBeNull();
  expect(parseKookUrlSize("not-a-url")).toBeNull();
  expect(parseKookUrlSize("https://imimagecdn.oopz.cn/assets/oMxOws0n0A0ls0cs.png")).toBeNull();
  expect(parseKookUrlSize("https://example.com/assets/oMxOws0n0A0ls0cs.png")).toBeNull();
  expect(parseKookUrlSize("https://img.kookapp.cn/assets/logo_1024.png")).toBeNull();
  expect(parseKookUrlSize("https://img.kookapp.cn/assets/item/quality_50_small.png")).toBeNull();
  expect(parseKookUrlSize("https://img.kookapp.cn/assets/2021-08/96d665b3251168c254081e7b224f15eb.png")).toBeNull();
  expect(parseKookUrlSize("https://img.kookapp.cn/attachments/2026-04/30/69f31846713df.gif/preview")).toBeNull();
  expect(parseKookUrlSize("https://img.kookapp.cn/attachments/2023-10/23/oMxOws0n0A0ls0cs.mp4")).toBeNull();
  expect(parseKookUrlSize("https://img.kookapp.cn/other/oMxOws0n0A0ls0cs.png")).toBeNull();
  expect(parseKookUrlSize("https://img.kookapp.cn/assets/2026-08/11/oMxOws0n0A000000.png")).toBeNull();
  expect(parseKookUrlSize("https://img.kookapp.cn/assets/2026-08/11/oMxOws0n0Azzzzzz.png")).toBeNull();
});

test("fitImageSize 等比缩放且绝不放大原图", () => {
  expect(fitImageSize(16, 16)).toEqual({ width: 16, height: 16 });
  expect(fitImageSize(240, 120)).toEqual({ width: 240, height: 120 });
  expect(fitImageSize(600, 300)).toEqual({ width: 600, height: 300 });
  expect(fitImageSize(1200, 200)).toEqual({ width: 600, height: 100 });
  expect(fitImageSize(1920, 1080)).toEqual({ width: 533.33, height: 300 });
  expect(fitImageSize(20, 1000)).toEqual({ width: 6, height: 300 });
  expect(fitImageSize(1000, 20)).toEqual({ width: 600, height: 12 });
  expect(fitImageSize(0, 100)).toBeNull();
  expect(fitImageSize(100, -10)).toBeNull();
  expect(fitImageSize(Number.NaN, 100)).toBeNull();
});

test("fitVideoSize 对齐官方 scaleByMaxSize 并受 600x300 与卡片宽度约束", () => {
  expect(fitVideoSize(1920, 1080)).toEqual({ width: 400, height: 225 });
  expect(fitVideoSize(1080, 1920)).toEqual({ width: 168.75, height: 300 });
  expect(fitVideoSize(1000, 1000)).toEqual({ width: 300, height: 300 });
  expect(fitVideoSize(320, 180)).toEqual({ width: 400, height: 225 });
  expect(fitVideoSize(1920, 1080, 436, 436, 300)).toEqual({ width: 436, height: 245.25 });
  expect(fitVideoSize(1920, 1080, 276, 276, 300)).toEqual({ width: 276, height: 155.25 });
  expect(fitVideoSize(0, 100)).toBeNull();
});

test("fitCardImageSize、fitStickerSize 与 resolveMediaSize 正确计算尺寸", () => {
  expect(fitCardImageSize(1200, 600, "lg")).toEqual({ width: 436, height: 218 });
  expect(fitCardImageSize(600, 1200, "lg")).toEqual({ width: 218, height: 436 });
  expect(fitCardImageSize(200, 100, "lg")).toEqual({ width: 200, height: 100 });
  expect(fitCardImageSize(1200, 600, "sm")).toEqual({ width: 276, height: 138 });
  expect(fitCardImageSize(600, 1200, "sm")).toEqual({ width: 138, height: 276 });
  expect(fitCardImageSize(100, 50, "sm")).toEqual({ width: 100, height: 50 });

  expect(fitStickerSize(280, 140)).toEqual({ width: 140, height: 70 });
  expect(fitStickerSize(100, 200)).toEqual({ width: 70, height: 140 });
  expect(fitStickerSize(80, 60)).toEqual({ width: 80, height: 60 });

  expect(resolveMediaSize(800, 600, "https://img.kookapp.cn/assets/2026-08/11/oMxOws0n0A0ls0cs.png")).toEqual({
    width: 800,
    height: 600,
  });
  expect(resolveMediaSize(undefined, undefined, "https://img.kookapp.cn/assets/2026-08/11/oMxOws0n0A0ls0cs.png")).toEqual({
    width: 784,
    height: 460,
  });
  expect(resolveMediaSize(undefined, undefined, "https://example.com/plain.png")).toBeNull();
});
