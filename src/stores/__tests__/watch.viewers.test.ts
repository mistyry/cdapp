import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  flush,
  installWatchMocks,
  resetWatchMockState,
  watchMockState,
} from "./helpers/watchFixture";

installWatchMocks();

const { forgetAccountCache } = await import("../../lib/accountState");
const { resetVoice, setVoice } = await import("../voice");
const { setShare } = await import("../share");
const { startWatch, stopWatch, watch } = await import("../watch");

beforeAll(() => installWatchMocks());

beforeEach(async () => {
  await stopWatch();
  resetWatchMockState();
  forgetAccountCache();
  resetVoice();
  setVoice({ channelId: "c1", phase: "connected" });
  setShare({ phase: "idle", channelId: "", watchable: false });
});

test("观看 store 更新观众名单与上限并在停止或结束时重置", async () => {
  await startWatch("c1", "u8");
  const ev = watchMockState.handlers.get("watch://event")!;
  ev({
    payload: {
      generation: 7,
      state: { kind: "viewers", viewers: [{ id: "me" }, { id: "u2", name: "乙" }], limit: 20 },
    },
  });
  expect(watch.viewers).toEqual([{ id: "me" }, { id: "u2", name: "乙" }]);
  expect(watch.viewerLimit).toBe(20);

  ev({ payload: { generation: 6, state: { kind: "viewers", viewers: [], limit: 5 } } });
  expect(watch.viewers).toEqual([{ id: "me" }, { id: "u2", name: "乙" }]);
  expect(watch.viewerLimit).toBe(20);

  await stopWatch();
  expect(watch.viewers).toEqual([]);
  expect(watch.viewerLimit).toBe(0);

  await startWatch("c1", "u8");
  ev({ payload: { generation: 7, state: { kind: "viewers", viewers: [{ id: "me" }], limit: null } } });
  expect(watch.viewers).toEqual([{ id: "me" }]);
  expect(watch.viewerLimit).toBe(0);
  ev({ payload: { generation: 7, state: { kind: "ended", message: null } } });
  await flush();
  expect(watch.viewers).toEqual([]);
  expect(watch.viewerLimit).toBe(0);
});
