import { describe, expect, test } from "bun:test";
import {
  MAX_VIEWER_AVATARS,
  fitViewerAvatars,
  placeViewerPop,
  resolveViewerList,
  viewerCountText,
  viewerTitleText,
} from "../screenViewers";

describe("screenViewers", () => {
  test("按优先级补齐观众信息、去重保序并排除目标用户", () => {
    const out = resolveViewerList(
      [
        { id: "liver", name: "主播" },
        { id: "me", name: "后端自己", avatar: "https://b.test/me.png" },
        { id: "u-peer", name: "后端同行", avatar: "https://b.test/peer.png" },
        { id: "u-peer" },
        { id: "u-ch", name: "后端频道" },
        { id: "u-mem-nick", name: "后端成员1" },
        { id: "u-mem-user", name: "后端成员2" },
        { id: "u-backend", name: "后端直传", avatar: "https://b.test/back.png" },
        { id: "u-unknown" },
        { id: "   " },
      ],
      "liver",
      {
        me: { id: "me", name: "本端自己", avatar: "https://me.test/a.png" },
        peers: [{ id: "u-peer", name: "语音频道同行", avatar: "" }],
        channelUsers: [
          { id: "u-peer", name: "频道列表同行", avatar: "https://ch.test/peer.png" },
          { id: "u-ch", name: "频道列表成员", avatar: "https://ch.test/ch.png" },
        ],
        members: [
          { id: "u-mem-nick", username: "原名1", nickname: "群昵称1", avatar: "https://m.test/1.png" },
          { id: "u-mem-user", username: "原名2", nickname: "", avatar: "https://m.test/2.png" },
        ],
      },
    );

    expect(out).toEqual([
      { id: "me", name: "本端自己", avatar: "https://me.test/a.png" },
      { id: "u-peer", name: "语音频道同行", avatar: "https://ch.test/peer.png" },
      { id: "u-ch", name: "频道列表成员", avatar: "https://ch.test/ch.png" },
      { id: "u-mem-nick", name: "群昵称1", avatar: "https://m.test/1.png" },
      { id: "u-mem-user", name: "原名2", avatar: "https://m.test/2.png" },
      { id: "u-backend", name: "后端直传", avatar: "https://b.test/back.png" },
      { id: "u-unknown", name: "未知用户", avatar: "" },
    ]);
  });

  test("占位名不短路且不误杀正常全数字昵称", () => {
    const out = resolveViewerList(
      [
        { id: "uid-abcdef01", name: "远端真名A" },
        { id: "uid-12345678", name: "远端真名B" },
        { id: "uid-pid-only", name: "远端真名C" },
        { id: "uid-num-nick", name: "后端名" },
        { id: "uid-only-ph1" },
        { id: "uid-only-unk" },
      ],
      "",
      {
        peers: [
          { id: "uid-abcdef01", name: "未知用户", avatar: "" },
          { id: "uid-12345678", name: "uid-1234", avatar: "" },
          { id: "uid-pid-only", name: "3003", avatar: "" },
          { id: "uid-num-nick", name: "9527", avatar: "" },
          { id: "uid-only-ph1", name: "uid-only", avatar: "" },
          { id: "uid-only-unk", name: "未知用户", avatar: "" },
        ],
        channelUsers: [
          { id: "uid-abcdef01", name: "uid-abcdef01", avatar: "" },
          { id: "uid-pid-only", name: "3003", avatar: "", pid: "3003", commonId: "3003" },
          { id: "uid-num-nick", name: "其他名", avatar: "", pid: "4004" },
          { id: "uid-only-unk", name: "未知用户", avatar: "" },
        ],
        members: [
          { id: "uid-abcdef01", nickname: "群内真名A", username: "账号A", avatar: "" },
        ],
      },
    );

    expect(out).toEqual([
      { id: "uid-abcdef01", name: "群内真名A", avatar: "" },
      { id: "uid-12345678", name: "远端真名B", avatar: "" },
      { id: "uid-pid-only", name: "远端真名C", avatar: "" },
      { id: "uid-num-nick", name: "9527", avatar: "" },
      { id: "uid-only-ph1", name: "uid-only", avatar: "" },
      { id: "uid-only-unk", name: "未知用户", avatar: "" },
    ]);
  });

  test("通过 channelUsers 与 me 的 pid/commonId 索引命中成员并规范去重与排除", () => {
    const out = resolveViewerList(
      [
        { id: "9001" },
        { id: "1001" },
        { id: "uid-me" },
        { id: "2002" },
        { id: "uid-a" },
        { id: "c-3003" },
      ],
      "uid-host",
      {
        me: { id: "uid-me", name: "我自己", avatar: "https://me.test/1.png", pid: "1001" },
        peers: [{ id: "uid-a", name: "甲同行", avatar: "https://p.test/a.png" }],
        channelUsers: [
          { id: "uid-host", name: "主播", avatar: "", pid: "9001", commonId: "9001" },
          { id: "uid-a", name: "甲频道", avatar: "", pid: "2002" },
          { id: "uid-b", name: "乙频道", avatar: "https://ch.test/b.png", commonId: "c-3003" },
        ],
      },
    );

    expect(out).toEqual([
      { id: "uid-me", name: "我自己", avatar: "https://me.test/1.png" },
      { id: "uid-a", name: "甲同行", avatar: "https://p.test/a.png" },
      { id: "uid-b", name: "乙频道", avatar: "https://ch.test/b.png" },
    ]);
  });

  test("通过 members 的 pid/commonId 兜底索引命中成员、规范去重排除并过滤占位名", () => {
    const out = resolveViewerList(
      [
        { id: "7001" },
        { id: "5001", name: "后端真名A" },
        { id: "uid-m1" },
        { id: "c-6002", name: "后端真名B" },
      ],
      "uid-host-m",
      {
        peers: [{ id: "uid-m1", name: "5001", avatar: "" }],
        members: [
          {
            id: "uid-host-m",
            username: "主播成员",
            nickname: "",
            avatar: "",
            pid: "7001",
            commonId: "7001",
          },
          {
            id: "uid-m1",
            username: "成员甲",
            nickname: "群甲",
            avatar: "https://m.test/m1.png",
            pid: "5001",
          },
          {
            id: "uid-m2",
            username: "c-6002",
            nickname: "",
            avatar: "https://m.test/m2.png",
            commonId: "c-6002",
          },
        ],
      },
    );

    expect(out).toEqual([
      { id: "uid-m1", name: "群甲", avatar: "https://m.test/m1.png" },
      { id: "uid-m2", name: "后端真名B", avatar: "https://m.test/m2.png" },
    ]);
  });

  test("人数与弹层标题文案单一明确且无冗余标点", () => {
    expect(viewerCountText(0, 0)).toBe("0");
    expect(viewerCountText(3, 0)).toBe("3");
    expect(viewerCountText(0, 20)).toBe("0/20");
    expect(viewerCountText(3, 20)).toBe("3/20");
    expect(viewerTitleText(0, 0)).toBe("观众 0");
    expect(viewerTitleText(3, 20)).toBe("观众 3/20");
    for (const s of [viewerTitleText(0, 0), viewerTitleText(3, 20)]) {
      expect(s).not.toMatch(/[()（），,·]/);
    }
  });

  test("按可用宽度计算完整可容纳的头像数量且不超过上限", () => {
    expect(fitViewerAvatars(0, 5)).toBe(0);
    expect(fitViewerAvatars(23, 5)).toBe(0);
    expect(fitViewerAvatars(24, 5)).toBe(1);
    expect(fitViewerAvatars(51, 5)).toBe(1);
    expect(fitViewerAvatars(52, 5)).toBe(2);
    expect(fitViewerAvatars(220, 12)).toBe(MAX_VIEWER_AVATARS);
    expect(fitViewerAvatars(500, 12)).toBe(MAX_VIEWER_AVATARS);
    expect(fitViewerAvatars(500, 3)).toBe(3);
    expect(fitViewerAvatars(500, 0)).toBe(0);
  });

  test("弹层在常规与紧凑视口四角边界均保留至少 8px 留白", () => {
    const cases = [
      { trigger: { left: 16, top: 550, width: 80 }, viewport: { width: 960, height: 600 } },
      { trigger: { left: 0, top: 580, width: 50 }, viewport: { width: 960, height: 600 } },
      { trigger: { left: 900, top: 550, width: 50 }, viewport: { width: 960, height: 600 } },
      { trigger: { left: 300, top: 120, width: 80 }, viewport: { width: 960, height: 600 } },
      { trigger: { left: 40, top: 1000, width: 120 }, viewport: { width: 1920, height: 1080 } },
    ];
    for (const { trigger, viewport } of cases) {
      const rect = placeViewerPop(trigger, viewport);
      expect(rect.left).toBeGreaterThanOrEqual(8);
      expect(rect.left + rect.width).toBeLessThanOrEqual(viewport.width - 8);
      expect(rect.bottom).toBeGreaterThanOrEqual(8);
      expect(viewport.height - rect.bottom - rect.maxHeight).toBeGreaterThanOrEqual(8);
      expect(rect.maxHeight).toBeGreaterThanOrEqual(64);
    }
  });

  test("960x600 含 36px 标题栏时弹层顶边不低于 44px 绝不遮挡标题栏", () => {
    const viewport = { width: 960, height: 600 };
    for (const top of [120, 240, 280, 320, 540]) {
      const rect = placeViewerPop({ left: 320, top, width: 84 }, viewport, 228, 8, 8, 280, 36);
      const popTop = viewport.height - rect.bottom - rect.maxHeight;
      expect(popTop).toBeGreaterThanOrEqual(44);
      expect(rect.maxHeight).toBeGreaterThanOrEqual(64);
    }
  });
});
