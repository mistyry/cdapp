import { expect, test } from "bun:test";
import {
  ABS_MIN_VIEWER_SCALE,
  FIT_NEAR_ACTUAL,
  MIN_VIEWER_SCALE,
  clampImagePan,
  computeImageFit,
  computeVideoShellSize,
  resolveImageDblClickTarget,
  resolveImageToggleAction,
} from "../viewerGeom";

test("computeImageFit 为顶栏、底栏与多图左右翻页键预留安全区", () => {
  const wideMulti = computeImageFit(1920, 1080, 0, 1360, 824, true);
  expect(wideMulti.fit * 1920).toBeLessThanOrEqual(1360 - 160 + 0.01);
  expect(wideMulti.fit * 1080).toBeLessThanOrEqual(824 - 176 + 0.01);
  const top = (824 - wideMulti.fit * 1080) / 2;
  const left = (1360 - wideMulti.fit * 1920) / 2;
  expect(top).toBeGreaterThanOrEqual(88 - 0.01);
  expect(left).toBeGreaterThanOrEqual(80 - 0.01);

  const single = computeImageFit(1920, 1080, 0, 1360, 824, false);
  expect(single.fit).toBeGreaterThanOrEqual(wideMulti.fit);

  const small = computeImageFit(200, 120, 0, 1360, 824, true);
  expect(small.fit).toBe(1);
  expect(small.minScale).toBe(MIN_VIEWER_SCALE);
});

test("computeImageFit 为超长图放宽动态最小缩放并不钳死在 0.1", () => {
  const longImg = computeImageFit(600, 20000, 0, 1360, 824, true);
  expect(longImg.rawFit).toBeLessThan(MIN_VIEWER_SCALE);
  expect(longImg.minScale).toBeCloseTo(longImg.rawFit, 5);
  expect(longImg.fit).toBeCloseTo(longImg.rawFit, 5);
  expect(longImg.fit * 20000).toBeLessThanOrEqual(824 - 176 + 0.01);

  const extreme = computeImageFit(600, 100000, 0, 1360, 824, false);
  expect(extreme.minScale).toBe(ABS_MIN_VIEWER_SCALE);
  expect(extreme.fit).toBe(ABS_MIN_VIEWER_SCALE);

  const rotated = computeImageFit(20000, 600, 90, 1360, 824, true);
  expect(rotated.fit).toBeCloseTo(longImg.fit, 5);
});

test("clampImagePan 始终在视口安全区内保留可拖回区域并适配旋转", () => {
  const large = clampImagePan(99999, 99999, 2000, 1500, 0, 1, 1360, 824);
  const leftEdge = 1360 / 2 + large.tx - 2000 / 2;
  const topEdge = 824 / 2 + large.ty - 1500 / 2;
  expect(leftEdge).toBeLessThanOrEqual(1360 - 120 + 0.01);
  expect(topEdge).toBeLessThanOrEqual(824 - 72 - 120 + 0.01);

  const neg = clampImagePan(-99999, -99999, 2000, 1500, 0, 1, 1360, 824);
  const rightEdge = 1360 / 2 + neg.tx + 2000 / 2;
  const bottomEdge = 824 / 2 + neg.ty + 1500 / 2;
  expect(rightEdge).toBeGreaterThanOrEqual(120 - 0.01);
  expect(bottomEdge).toBeGreaterThanOrEqual(60 + 120 - 0.01);

  const tiny = clampImagePan(5000, 5000, 40, 40, 0, 1, 1360, 824);
  expect(1360 / 2 + tiny.tx + 20).toBeLessThanOrEqual(1360 + 0.01);
  expect(824 / 2 + tiny.ty + 20).toBeLessThanOrEqual(824 - 72 + 0.01);

  const rot = clampImagePan(99999, 99999, 2000, 400, 90, 1, 1360, 824);
  const rotRight = 1360 / 2 + rot.tx - 400 / 2;
  const rotTop = 824 / 2 + rot.ty - 2000 / 2;
  expect(rotRight).toBeLessThanOrEqual(1360 - 120 + 0.01);
  expect(rotTop).toBeLessThanOrEqual(824 - 72 - 120 + 0.01);
});

test("computeVideoShellSize 为横屏保持宽舒并在竖屏时收缩宽度避免巨型黑柱", () => {
  const landscape = computeVideoShellSize(1920, 1080, 1360, 824);
  expect(landscape.width).toBe(960);
  expect(landscape.maxSurfaceHeight).toBeGreaterThanOrEqual(600);

  const portrait = computeVideoShellSize(1080, 1920, 1360, 824);
  expect(portrait.width).toBe(440);
  expect(portrait.width).toBeLessThan(landscape.width);

  const square = computeVideoShellSize(1080, 1080, 1360, 824);
  expect(square.width).toBeGreaterThan(440);
  expect(square.width).toBeLessThan(960);

  const narrow = computeVideoShellSize(1920, 1080, 500, 500);
  expect(narrow.width).toBeLessThanOrEqual(500 - 152);
});

test("resolveImageToggleAction 与 resolveImageDblClickTarget 统一 0.98 阈值且无死区", () => {
  expect(FIT_NEAR_ACTUAL).toBeCloseTo(0.98, 6);

  expect(resolveImageToggleAction(0.5, 0.5, "fit", 0, 0)).toBe("actual");
  expect(resolveImageToggleAction(0.5, 1, "custom", 0, 0)).toBe("fit");
  expect(resolveImageToggleAction(0.5, 1.5, "custom", 0, 0)).toBe("actual");
  expect(resolveImageDblClickTarget(0.5, 0.5, "fit")).toBe(1);
  expect(resolveImageDblClickTarget(0.5, 1, "custom")).toBe("fit");

  expect(resolveImageToggleAction(0.979, 0.979, "fit", 0, 0)).toBe("actual");
  expect(resolveImageToggleAction(0.979, 1, "custom", 0, 0)).toBe("fit");
  expect(resolveImageDblClickTarget(0.979, 0.979, "fit")).toBe(1);

  expect(resolveImageToggleAction(0.98, 0.98, "fit", 0, 0)).toBe("double");
  expect(resolveImageToggleAction(0.985, 0.985, "fit", 0, 0)).toBe("double");
  expect(resolveImageToggleAction(0.985, 0.99, "custom", 0, 0)).toBe("double");
  expect(resolveImageToggleAction(0.985, 0.985, "custom", 12, 0)).toBe("fit");
  expect(resolveImageToggleAction(0.985, 2, "custom", 0, 0)).toBe("fit");
  expect(resolveImageDblClickTarget(0.98, 0.98, "fit")).toBe(2);
  expect(resolveImageDblClickTarget(0.985, 0.985, "fit")).toBe(2);
  expect(resolveImageDblClickTarget(0.985, 2, "custom")).toBe("fit");

  expect(resolveImageToggleAction(1, 1, "fit", 0, 0)).toBe("double");
  expect(resolveImageToggleAction(1, 0.8, "custom", 0, 0)).toBe("fit");
  expect(resolveImageToggleAction(1, 2, "custom", 0, 0)).toBe("fit");
  expect(resolveImageDblClickTarget(1, 1, "fit")).toBe(2);
  expect(resolveImageDblClickTarget(1, 2, "custom")).toBe("fit");
});
