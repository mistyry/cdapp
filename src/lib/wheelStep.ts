export const WHEEL_STEP = 5;

export function wheelStep(value: number, deltaY: number, max: number, step = WHEEL_STEP) {
  if (!deltaY || !Number.isFinite(deltaY)) return value;
  const base = Math.max(0, Math.min(max, Math.round(Number.isFinite(value) ? value : 0)));
  const next = deltaY < 0 ? Math.floor(base / step) * step + step : Math.ceil(base / step) * step - step;
  return Math.max(0, Math.min(max, next));
}

export function wheelAdjust(get: () => number, set: (v: number) => void, max: () => number) {
  return (e: WheelEvent) => {
    if (!e.deltaY || e.ctrlKey) return;
    e.preventDefault();
    e.stopPropagation();
    const v = wheelStep(get(), e.deltaY, max());
    if (v !== get()) set(v);
  };
}
