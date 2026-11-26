export const MIN_VIEWER_SCALE = 0.1;
export const ABS_MIN_VIEWER_SCALE = 0.01;
export const MAX_VIEWER_SCALE = 8;
export const FIT_ACTUAL_EPS = 0.02;
export const FIT_NEAR_ACTUAL = 1 - FIT_ACTUAL_EPS;

export type ImageToggleAction = "double" | "actual" | "fit";

export function resolveImageToggleAction(
  fit: number,
  scale: number,
  mode: "fit" | "custom",
  tx: number,
  ty: number,
): ImageToggleAction {
  if (fit >= FIT_NEAR_ACTUAL) {
    const atBase = (mode === "fit" || Math.abs(scale - fit) <= FIT_ACTUAL_EPS + 0.001)
      && Math.abs(tx) <= 1
      && Math.abs(ty) <= 1;
    return atBase ? "double" : "fit";
  }
  if (mode === "fit") return "actual";
  return Math.abs(scale - 1) > FIT_ACTUAL_EPS ? "actual" : "fit";
}

export function resolveImageDblClickTarget(
  fit: number,
  scale: number,
  mode: "fit" | "custom",
): number | "fit" {
  if (mode === "fit" || Math.abs(scale - fit) <= FIT_ACTUAL_EPS + 0.001) {
    return fit >= FIT_NEAR_ACTUAL ? 2 : 1;
  }
  return "fit";
}

export function computeImageFit(
  natW: number,
  natH: number,
  rot: number,
  stageW: number,
  stageH: number,
  hasMany: boolean,
): { fit: number; minScale: number; rawFit: number } {
  const bw = rot % 180 === 0 ? natW : natH;
  const bh = rot % 180 === 0 ? natH : natW;
  if (!(bw > 0 && bh > 0 && stageW > 0 && stageH > 0)) {
    return { fit: 1, minScale: MIN_VIEWER_SCALE, rawFit: 1 };
  }
  const sideMargin = hasMany ? 80 : 48;
  const vertMargin = 88;
  const availW = Math.max(120, stageW - sideMargin * 2);
  const availH = Math.max(120, stageH - vertMargin * 2);
  const rawFit = Math.min(1, availW / bw, availH / bh);
  const minScale = Math.min(MIN_VIEWER_SCALE, Math.max(ABS_MIN_VIEWER_SCALE, rawFit));
  const fit = Math.max(minScale, rawFit);
  return { fit, minScale, rawFit };
}

export function clampImagePan(
  tx: number,
  ty: number,
  natW: number,
  natH: number,
  rot: number,
  scale: number,
  stageW: number,
  stageH: number,
): { tx: number; ty: number } {
  const bw = (rot % 180 === 0 ? natW : natH) * scale;
  const bh = (rot % 180 === 0 ? natH : natW) * scale;
  if (!(bw > 0 && bh > 0 && stageW > 0 && stageH > 0)) return { tx: 0, ty: 0 };
  const keepX = Math.min(bw, Math.max(48, Math.min(120, stageW * 0.25)));
  const maxTx = Math.max(0, (stageW + bw) / 2 - keepX);
  const nextX = Math.max(-maxTx, Math.min(maxTx, tx));
  const topSafe = 60;
  const bottomSafe = 72;
  const usableH = Math.max(96, stageH - topSafe - bottomSafe);
  const keepY = Math.min(bh, Math.max(48, Math.min(120, usableH * 0.25)));
  const maxTy = (stageH + bh) / 2 - bottomSafe - keepY;
  const minTy = -((stageH + bh) / 2 - topSafe - keepY);
  const nextY = minTy > maxTy ? 0 : Math.max(minTy, Math.min(maxTy, ty));
  return { tx: nextX, ty: nextY };
}

export function computeVideoShellSize(
  natW: number,
  natH: number,
  stageW: number,
  stageH: number,
): { width: number; maxSurfaceHeight: number } {
  const availW = Math.max(320, stageW - 152);
  const availH = Math.max(220, stageH - 88);
  const maxSurfaceHeight = Math.max(200, availH - 74);
  const ar = natW > 0 && natH > 0 ? natW / natH : 16 / 9;
  const idealW = Math.round(maxSurfaceHeight * ar);
  const minW = Math.min(440, availW);
  const maxW = Math.min(960, availW);
  const width = Math.max(minW, Math.min(maxW, idealW));
  return { width, maxSurfaceHeight };
}
