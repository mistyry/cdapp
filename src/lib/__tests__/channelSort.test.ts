import { describe, expect, test } from "bun:test";
import type { Channel, Group } from "../../stores/types";
import {
  canChannelDrop,
  channelBucket,
  isSortableChannel,
  planChannelDrop,
  previewChannelSort,
} from "../channelSort";

function ch(id: string, kind: "text" | "voice" | "article" | "unknown", parentId: string | null = null): Channel {
  if (kind === "article") {
    return { id, name: id, type: "unknown", article: true, parentId };
  }
  return { id, name: id, type: kind, parentId };
}

function sampleGroups(): Group[] {
  return [
    {
      id: "_0",
      name: "",
      loose: true,
      channels: [ch("lt1", "text"), ch("lv1", "voice")],
    },
    {
      id: "catA",
      name: "分组A",
      channels: [
        ch("t1", "text", "catA"),
        ch("a1", "article", "catA"),
        ch("t2", "text", "catA"),
        ch("v1", "voice", "catA"),
        ch("v2", "voice", "catA"),
      ],
    },
    {
      id: "catB",
      name: "分组B",
      channels: [ch("bt1", "text", "catB"), ch("bv1", "voice", "catB")],
    },
    {
      id: "catC",
      name: "空分组C",
      channels: [],
    },
  ];
}

describe("channelBucket 与 isSortableChannel", () => {
  test("文字与帖子归属 text 桶，语音归属 voice 桶，未知非帖子不可排序", () => {
    expect(channelBucket(ch("t", "text"))).toBe("text");
    expect(channelBucket(ch("a", "article"))).toBe("text");
    expect(channelBucket(ch("v", "voice"))).toBe("voice");
    expect(isSortableChannel(ch("t", "text"))).toBe(true);
    expect(isSortableChannel(ch("a", "article"))).toBe(true);
    expect(isSortableChannel(ch("v", "voice"))).toBe(true);
    expect(isSortableChannel(ch("u", "unknown"))).toBe(false);
  });
});

describe("KOOK 拖拽排序规划", () => {
  test("分类仅能互排，1-based level 计入无分组频道数", () => {
    const groups = sampleGroups();
    const p1 = planChannelDrop(
      "kook",
      groups,
      { kind: "category", groupId: "catC" },
      { kind: "category", groupId: "catA" },
      "before",
    );
    expect(p1).toEqual({
      kind: "kook_sort",
      channelId: "catC",
      level: 3,
      parentId: "0",
      askSync: false,
    });
    const prev1 = previewChannelSort(groups, p1!);
    expect(prev1.filter((g) => !g.loose).map((g) => g.id)).toEqual(["catC", "catA", "catB"]);

    const p2 = planChannelDrop(
      "kook",
      groups,
      { kind: "category", groupId: "catA" },
      { kind: "category", groupId: "catC" },
      "after",
    );
    expect(p2).toEqual({
      kind: "kook_sort",
      channelId: "catA",
      level: 5,
      parentId: "0",
      askSync: false,
    });

    expect(
      planChannelDrop(
        "kook",
        groups,
        { kind: "category", groupId: "catA" },
        { kind: "category", groupId: "catB" },
        "before",
      ),
    ).toBeNull();

    expect(
      canChannelDrop(
        { kind: "category", groupId: "catA" },
        { kind: "category", groupId: "catB" },
        "into",
      ),
    ).toBe(false);

    expect(
      canChannelDrop(
        { kind: "category", groupId: "catA" },
        { kind: "channel", channelId: "lt1", groupId: null, bucket: "text" },
        "before",
      ),
    ).toBe(false);
  });

  test("同组内文字与帖子混排，语音桶从 textBucketCount + 1 起始，禁止跨桶落位", () => {
    const groups = sampleGroups();

    const pArticle = planChannelDrop(
      "kook",
      groups,
      { kind: "channel", channelId: "a1", groupId: "catA", bucket: "text" },
      { kind: "channel", channelId: "t1", groupId: "catA", bucket: "text" },
      "before",
    );
    expect(pArticle).toEqual({
      kind: "kook_sort",
      channelId: "a1",
      level: 1,
      parentId: "catA",
      askSync: false,
    });
    expect(previewChannelSort(groups, pArticle!).find((g) => g.id === "catA")?.channels.map((c) => c.id)).toEqual([
      "a1",
      "t1",
      "t2",
      "v1",
      "v2",
    ]);

    const pVoice = planChannelDrop(
      "kook",
      groups,
      { kind: "channel", channelId: "v2", groupId: "catA", bucket: "voice" },
      { kind: "channel", channelId: "v1", groupId: "catA", bucket: "voice" },
      "before",
    );
    expect(pVoice).toEqual({
      kind: "kook_sort",
      channelId: "v2",
      level: 4,
      parentId: "catA",
      askSync: false,
    });
    expect(previewChannelSort(groups, pVoice!).find((g) => g.id === "catA")?.channels.map((c) => c.id)).toEqual([
      "t1",
      "a1",
      "t2",
      "v2",
      "v1",
    ]);

    expect(
      planChannelDrop(
        "kook",
        groups,
        { kind: "channel", channelId: "t1", groupId: "catA", bucket: "text" },
        { kind: "channel", channelId: "v1", groupId: "catA", bucket: "voice" },
        "before",
      ),
    ).toBeNull();

    expect(
      planChannelDrop(
        "kook",
        groups,
        { kind: "channel", channelId: "v1", groupId: "catA", bucket: "voice" },
        { kind: "channel", channelId: "a1", groupId: "catA", bucket: "text" },
        "after",
      ),
    ).toBeNull();

    expect(
      planChannelDrop(
        "kook",
        groups,
        { kind: "channel", channelId: "t1", groupId: "catA", bucket: "text" },
        { kind: "channel", channelId: "a1", groupId: "catA", bucket: "text" },
        "before",
      ),
    ).toBeNull();
  });

  test("跨组移入触发 askSync，移至无分组不触发 askSync，从顶层移入分组触发 askSync", () => {
    const groups = sampleGroups();

    const toEmptyCat = planChannelDrop(
      "kook",
      groups,
      { kind: "channel", channelId: "t1", groupId: "catA", bucket: "text" },
      { kind: "category", groupId: "catC" },
      "into",
    );
    expect(toEmptyCat).toEqual({
      kind: "kook_sort",
      channelId: "t1",
      level: 1,
      parentId: "catC",
      askSync: true,
    });

    const voiceIntoB = planChannelDrop(
      "kook",
      groups,
      { kind: "channel", channelId: "v1", groupId: "catA", bucket: "voice" },
      { kind: "category", groupId: "catB" },
      "into",
    );
    expect(voiceIntoB).toEqual({
      kind: "kook_sort",
      channelId: "v1",
      level: 3,
      parentId: "catB",
      askSync: true,
    });

    const toLoose = planChannelDrop(
      "kook",
      groups,
      { kind: "channel", channelId: "t1", groupId: "catA", bucket: "text" },
      { kind: "loose" },
      "into",
    );
    expect(toLoose).toEqual({
      kind: "kook_sort",
      channelId: "t1",
      level: 2,
      parentId: "0",
      askSync: false,
    });

    const looseIntoCat = planChannelDrop(
      "kook",
      groups,
      { kind: "channel", channelId: "lt1", groupId: null, bucket: "text" },
      { kind: "category", groupId: "catB" },
      "into",
    );
    expect(looseIntoCat).toEqual({
      kind: "kook_sort",
      channelId: "lt1",
      level: 2,
      parentId: "catB",
      askSync: true,
    });

    expect(
      planChannelDrop(
        "kook",
        groups,
        { kind: "channel", channelId: "lt1", groupId: null, bucket: "text" },
        { kind: "loose" },
        "into",
      ),
    ).toBeNull();

    expect(
      planChannelDrop(
        "kook",
        groups,
        { kind: "channel", channelId: "t1", groupId: "catA", bucket: "text" },
        { kind: "category", groupId: "catA" },
        "into",
      ),
    ).toBeNull();
  });
});

describe("OOPZ 拖拽排序规划", () => {
  test("自定义分类重排不包含无分类，位置不变不产出请求", () => {
    const groups = sampleGroups();
    const p = planChannelDrop(
      "oopz",
      groups,
      { kind: "category", groupId: "catC" },
      { kind: "category", groupId: "catA" },
      "before",
    );
    expect(p).toEqual({
      kind: "oopz_group_drag",
      groups: ["catC", "catA", "catB"],
    });
    const prev = previewChannelSort(groups, p!);
    expect(prev[0].loose).toBe(true);
    expect(prev.slice(1).map((g) => g.id)).toEqual(["catC", "catA", "catB"]);

    expect(
      planChannelDrop(
        "oopz",
        groups,
        { kind: "category", groupId: "catA" },
        { kind: "category", groupId: "catB" },
        "before",
      ),
    ).toBeNull();
  });

  test("同组与跨组频道拖拽仅包含目标桶频道 ID，支持移入无分类并拦截跨桶", () => {
    const groups = sampleGroups();

    const sameText = planChannelDrop(
      "oopz",
      groups,
      { kind: "channel", channelId: "a1", groupId: "catA", bucket: "text" },
      { kind: "channel", channelId: "t1", groupId: "catA", bucket: "text" },
      "before",
    );
    expect(sameText).toEqual({
      kind: "oopz_channel_drag",
      channelId: "a1",
      groupId: "catA",
      channels: ["a1", "t1", "t2"],
    });

    const sameVoice = planChannelDrop(
      "oopz",
      groups,
      { kind: "channel", channelId: "v2", groupId: "catA", bucket: "voice" },
      { kind: "channel", channelId: "v1", groupId: "catA", bucket: "voice" },
      "before",
    );
    expect(sameVoice).toEqual({
      kind: "oopz_channel_drag",
      channelId: "v2",
      groupId: "catA",
      channels: ["v2", "v1"],
    });

    const crossInto = planChannelDrop(
      "oopz",
      groups,
      { kind: "channel", channelId: "a1", groupId: "catA", bucket: "text" },
      { kind: "category", groupId: "catB" },
      "into",
    );
    expect(crossInto).toEqual({
      kind: "oopz_channel_drag",
      channelId: "a1",
      groupId: "catB",
      channels: ["bt1", "a1"],
    });
    const prevCross = previewChannelSort(groups, crossInto!);
    expect(prevCross.find((g) => g.id === "catA")?.channels.map((c) => c.id)).toEqual([
      "t1",
      "t2",
      "v1",
      "v2",
    ]);
    expect(prevCross.find((g) => g.id === "catB")?.channels.map((c) => c.id)).toEqual([
      "bt1",
      "a1",
      "bv1",
    ]);

    const toLoose = planChannelDrop(
      "oopz",
      groups,
      { kind: "channel", channelId: "t2", groupId: "catA", bucket: "text" },
      { kind: "loose" },
      "into",
    );
    expect(toLoose).toEqual({
      kind: "oopz_channel_drag",
      channelId: "t2",
      groupId: null,
      channels: ["lt1", "t2"],
    });

    const crossBucket = planChannelDrop(
      "oopz",
      groups,
      { kind: "channel", channelId: "t1", groupId: "catA", bucket: "text" },
      { kind: "channel", channelId: "bv1", groupId: "catB", bucket: "voice" },
      "after",
    );
    expect(crossBucket).toBeNull();
  });
});
