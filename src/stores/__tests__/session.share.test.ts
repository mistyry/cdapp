import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  auto,
  installSessionMocks,
  raw,
  resetKookSession,
} from "./helpers/sessionFixture";

installSessionMocks();

const { session, setSession, selectGuild, logout, onEvent, liveOf } = await import("../session");

beforeAll(() => installSessionMocks());
beforeEach(() => resetKookSession(logout, setSession));

const sys = (type: string, body: unknown) => onEvent({ type: "SYS_MSG", content: JSON.stringify({ type, body }) });
const voiceOf = (gid: string) => session.guilds.find((g) => g.id === gid)!.groups.flatMap((g) => g.channels).find((c) => c.type === "voice")!;

test("updated_guild 更新屏幕共享人数，缺少字段时保留原值", async () => {
  await selectGuild("A");
  sys("updated_guild", { id: "A", name: "A", live_count: 1 });
  expect(session.guilds.find((g) => g.id === "A")?.liveCount).toBe(1);
  sys("updated_guild", { id: "A", name: "A" });
  expect(session.guilds.find((g) => g.id === "A")?.liveCount).toBe(1);
  sys("updated_guild", { id: "A", name: "A", live_count: 0 });
  expect(session.guilds.find((g) => g.id === "A")?.liveCount).toBe(0);
});

test("屏幕共享状态：频道列表初始值、开播改档停播事件、非成员与其他频道忽略", async () => {
  const live = { resolution: 720, frameRate: 30, startTime: 1, audienceCount: 0, audienceLimit: 20 };
  auto.channels = ({ guildId }) => [
    { ...raw(`${guildId}-voice`, "v", 2), users: [
      { id: "u1", username: "a", nickname: "", identifyNum: "1", avatar: "", live },
      { id: "u2", username: "b", nickname: "", identifyNum: "2", avatar: "", live: null },
    ] },
    raw(`${guildId}-voice2`, "v2", 2),
  ];
  await selectGuild("A");
  expect(liveOf("A-voice", "u1")).toEqual(live);
  expect(liveOf("A-voice", "u2")).toBeUndefined();
  const ev = (uid: string, cid: string, info: unknown) =>
    onEvent({ type: "SYS_MSG", content: JSON.stringify({ type: "live_status_changed", body: { channel: { id: cid }, user: { id: uid, live_info: info } } }) });
  ev("u2", "A-voice", { in_live: true, resolution: 1080, frame_rate: 60, live_start_time: 5, audience_count: 1, audience_limit: 20 });
  expect(liveOf("A-voice", "u2")).toEqual({ resolution: 1080, frameRate: 60, startTime: 5, audienceCount: 1, audienceLimit: 20 });
  ev("u1", "A-voice", { in_live: false, resolution: 0 });
  expect(liveOf("A-voice", "u1")).toBeUndefined();
  expect(voiceOf("A").users?.map((u) => u.id)).toEqual(["u1", "u2"]);
  const before = JSON.stringify(session.guilds);
  ev("u9", "A-voice", { in_live: true, resolution: 720 });
  ev("u2", "A-voice2", { in_live: true, resolution: 720 });
  ev("u1", "A-voice", { in_live: false });
  expect(JSON.stringify(session.guilds)).toBe(before);
});
