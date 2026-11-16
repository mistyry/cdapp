import { expect, test } from "bun:test";
import { wheelAdjust, wheelStep } from "../wheelStep";
import { idleTimer } from "../idle";

test("滚轮向上加、向下减，步进 5 并对齐", () => {
  expect(wheelStep(50, -100, 200)).toBe(55);
  expect(wheelStep(50, 100, 200)).toBe(45);
  expect(wheelStep(52, -1, 200)).toBe(55);
  expect(wheelStep(52, 1, 200)).toBe(50);
  expect(wheelStep(98, -1, 100)).toBe(100);
  expect(wheelStep(100, -1, 100)).toBe(100);
  expect(wheelStep(2, 1, 100)).toBe(0);
  expect(wheelStep(0, 1, 100)).toBe(0);
  expect(wheelStep(150, 1, 100)).toBe(95);
  expect(wheelStep(40, 0, 100)).toBe(40);
});

test("滚轮调整阻止页面滚动且不在无变化时写入", () => {
  let v = 100;
  const sets: number[] = [];
  const h = wheelAdjust(() => v, (x) => { sets.push(x); v = x; }, () => 100);
  let prevented = 0;
  const ev = (deltaY: number, ctrlKey = false) => ({ deltaY, ctrlKey, preventDefault: () => prevented++, stopPropagation: () => {} }) as unknown as WheelEvent;
  h(ev(-100));
  expect(sets).toEqual([]);
  expect(prevented).toBe(1);
  h(ev(100));
  expect(v).toBe(95);
  h(ev(100, true));
  expect(v).toBe(95);
  expect(prevented).toBe(2);
});

test("空闲计时在忙碌时延后隐藏", async () => {
  const states: boolean[] = [];
  let busy = true;
  const t = idleTimer(10, (x) => states.push(x), () => busy);
  t.poke();
  await new Promise((r) => setTimeout(r, 25));
  expect(states).toEqual([false]);
  busy = false;
  await new Promise((r) => setTimeout(r, 25));
  expect(states).toEqual([false, true]);
  t.poke();
  expect(states[states.length - 1]).toBe(false);
  t.stop();
  await new Promise((r) => setTimeout(r, 25));
  expect(states[states.length - 1]).toBe(false);
});
