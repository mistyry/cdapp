import { expect, test } from "bun:test";
import {
  applyRailDrop,
  canDropOn,
  dissolveFolderInRail,
  extractPlatformFolders,
  folderColorHex,
  generateFolderId,
  KOOK_FOLDER_DEFAULT_COLOR,
  mergeUnifiedRail,
  parseHexColor,
  railItemKey,
  railScope,
  replaceFolderIdInOrder,
  resolveOopzCreatedFolderId,
  type UnifiedRailItem,
} from "../guildRail";
import type { RailItem } from "../guildFolders";

test("作用域、颜色转换与文件夹 ID 生成", () => {
  expect(railScope("k1", "o1")).toBe("k:k1|o:o1");
  expect(railScope("k1", "")).toBe("");
  expect(railScope(null, "o1")).toBe("");
  expect(folderColorHex(KOOK_FOLDER_DEFAULT_COLOR)).toBe("#8f8fff");
  expect(folderColorHex(null)).toBe("#8f8fff");
  expect(folderColorHex(0x36ccde)).toBe("#36ccde");
  expect(parseHexColor("#ff8080")).toBe(0xff8080);
  expect(parseHexColor("bad")).toBeNull();

  expect(generateFolderId("oopz", new Set(["new-100"]), 100)).toBe("new-101");
  const kid = generateFolderId("kook", new Set(["10000000"]), 0, () => 0);
  expect(kid).not.toBe("10000000");
  expect(/^\d{8}$/.test(kid)).toBe(true);
});

test("mergeUnifiedRail 保留跨平台交叉顺序并尊重单平台远端重排", () => {
  const kook: RailItem[] = [{ kind: "guild", id: "k2" }, { kind: "guild", id: "k1" }];
  const oopz: RailItem[] = [{ kind: "guild", id: "o1" }, { kind: "guild", id: "o2" }];
  const saved = ["kook:g:k1", "oopz:g:o1", "kook:g:k2", "oopz:g:o2"];

  const merged = mergeUnifiedRail(kook, oopz, saved);
  expect(merged.map((x) => x.key)).toEqual(["kook:g:k2", "oopz:g:o1", "kook:g:k1", "oopz:g:o2"]);
});

test("mergeUnifiedRail 兼容远端合组、解散与新增服务器", () => {
  const mergedGroup = mergeUnifiedRail(
    [{ kind: "folder", id: "f1", name: "组", color: 9408511, guildIds: ["k1", "k2"] }],
    [{ kind: "guild", id: "o1" }, { kind: "guild", id: "o2" }],
    ["oopz:g:o1", "kook:g:k1", "oopz:g:o2", "kook:g:k2"],
  );
  expect(mergedGroup.map((x) => x.key)).toEqual(["oopz:g:o1", "kook:f:f1", "oopz:g:o2"]);

  const dissolved = mergeUnifiedRail(
    [{ kind: "guild", id: "k1" }, { kind: "guild", id: "k2" }],
    [{ kind: "guild", id: "o1" }, { kind: "guild", id: "o2" }],
    ["oopz:g:o1", "kook:f:f1", "oopz:g:o2"],
  );
  expect(dissolved.map((x) => x.key)).toEqual(["oopz:g:o1", "kook:g:k1", "kook:g:k2", "oopz:g:o2"]);

  const joined = mergeUnifiedRail(
    [{ kind: "guild", id: "k1" }, { kind: "guild", id: "k3" }],
    [{ kind: "guild", id: "o1" }],
    ["oopz:g:o1", "kook:g:k1"],
  );
  expect(joined.map((x) => x.key)).toEqual(["oopz:g:o1", "kook:g:k1", "kook:g:k3"]);
});

test("跨平台顶层拖拽允许交叉排序且禁止跨平台合组", () => {
  const rail: UnifiedRailItem[] = [
    { kind: "guild", id: "k1", platform: "kook", key: "kook:g:k1" },
    { kind: "guild", id: "k2", platform: "kook", key: "kook:g:k2" },
    { kind: "guild", id: "o1", platform: "oopz", key: "oopz:g:o1" },
    { kind: "guild", id: "o2", platform: "oopz", key: "oopz:g:o2" },
  ];

  expect(
    canDropOn(
      { kind: "guild", platform: "oopz", guildId: "o1", fromFolderId: null },
      { kind: "top", key: "kook:g:k1", platform: "kook", itemKind: "guild", id: "k1" },
      "into",
    ),
  ).toBe(false);

  const crossOnly = applyRailDrop(
    rail,
    { kind: "guild", platform: "oopz", guildId: "o1", fromFolderId: null },
    { kind: "top", key: "kook:g:k1", platform: "kook", itemKind: "guild", id: "k1" },
    "before",
  )!;
  expect(crossOnly.nextKeys).toEqual(["oopz:g:o1", "kook:g:k1", "kook:g:k2", "oopz:g:o2"]);
  expect(crossOnly.changedPlatforms).toEqual([]);

  const crossAndOopz = applyRailDrop(
    rail,
    { kind: "guild", platform: "oopz", guildId: "o2", fromFolderId: null },
    { kind: "top", key: "kook:g:k1", platform: "kook", itemKind: "guild", id: "k1" },
    "before",
  )!;
  expect(crossAndOopz.nextKeys).toEqual(["oopz:g:o2", "kook:g:k1", "kook:g:k2", "oopz:g:o1"]);
  expect(crossAndOopz.changedPlatforms).toEqual(["oopz"]);
});

test("同平台合组、拖入、组内重排、拖出与解散文件夹", () => {
  const rail: UnifiedRailItem[] = [
    { kind: "guild", id: "k1", platform: "kook", key: "kook:g:k1" },
    { kind: "guild", id: "k2", platform: "kook", key: "kook:g:k2" },
    { kind: "guild", id: "k3", platform: "kook", key: "kook:g:k3" },
    { kind: "guild", id: "o1", platform: "oopz", key: "oopz:g:o1" },
    { kind: "guild", id: "o2", platform: "oopz", key: "oopz:g:o2" },
  ];

  const mergedKook = applyRailDrop(
    rail,
    { kind: "guild", platform: "kook", guildId: "k2", fromFolderId: null },
    { kind: "top", key: "kook:g:k1", platform: "kook", itemKind: "guild", id: "k1" },
    "into",
    { rand: () => 0.2 },
  )!;
  expect(mergedKook.changedPlatforms).toEqual(["kook"]);
  expect(mergedKook.createdFolderId).toBeTruthy();
  const fid = mergedKook.createdFolderId!;
  expect(mergedKook.rail[0]).toEqual({
    kind: "folder",
    id: fid,
    name: "",
    color: KOOK_FOLDER_DEFAULT_COLOR,
    guildIds: ["k1", "k2"],
    platform: "kook",
    key: railItemKey("kook", { kind: "folder", id: fid }),
  });

  const added = applyRailDrop(
    mergedKook.rail,
    { kind: "guild", platform: "kook", guildId: "k3", fromFolderId: null },
    { kind: "top", key: `kook:f:${fid}`, platform: "kook", itemKind: "folder", id: fid },
    "into",
  )!;
  expect(extractPlatformFolders(added.rail, "kook")[0].guildIds).toEqual(["k1", "k2", "k3"]);

  const innerReorder = applyRailDrop(
    added.rail,
    { kind: "guild", platform: "kook", guildId: "k3", fromFolderId: fid },
    { kind: "member", platform: "kook", folderId: fid, guildId: "k1" },
    "before",
  )!;
  expect(extractPlatformFolders(innerReorder.rail, "kook")[0].guildIds).toEqual(["k3", "k1", "k2"]);

  const draggedOut = applyRailDrop(
    innerReorder.rail,
    { kind: "guild", platform: "kook", guildId: "k2", fromFolderId: fid },
    { kind: "top", key: "oopz:g:o2", platform: "oopz", itemKind: "guild", id: "o2" },
    "after",
  )!;
  expect(draggedOut.nextKeys).toEqual([`kook:f:${fid}`, "oopz:g:o1", "oopz:g:o2", "kook:g:k2"]);
  expect(draggedOut.changedPlatforms).toEqual(["kook"]);

  const dissolved = dissolveFolderInRail(draggedOut.rail, "kook", fid)!;
  expect(dissolved.nextKeys).toEqual(["kook:g:k3", "kook:g:k1", "oopz:g:o1", "oopz:g:o2", "kook:g:k2"]);
  expect(dissolved.folders.map((f) => [f.id, f.guildIds])).toEqual([
    ["", ["k3"]],
    ["", ["k1"]],
    ["", ["k2"]],
  ]);

  const mergedOopz = applyRailDrop(
    rail,
    { kind: "guild", platform: "oopz", guildId: "o2", fromFolderId: null },
    { kind: "top", key: "oopz:g:o1", platform: "oopz", itemKind: "guild", id: "o1" },
    "into",
    { now: 1700000000 },
  )!;
  expect(mergedOopz.createdFolderId).toBe("new-1700000000");
  expect(mergedOopz.changedPlatforms).toEqual(["oopz"]);
  const folderEntry = mergedOopz.rail.find((it) => it.kind === "folder")!;
  expect(folderEntry.kind === "folder" && folderEntry.color).toBeNull();
});

test("单成员文件夹拖出自动解体且文件夹不可嵌套", () => {
  const rail: UnifiedRailItem[] = [
    { kind: "folder", id: "f1", name: "单", color: 9408511, guildIds: ["k1"], platform: "kook", key: "kook:f:f1" },
    { kind: "folder", id: "f2", name: "二", color: 9408511, guildIds: ["k2", "k3"], platform: "kook", key: "kook:f:f2" },
  ];

  expect(
    canDropOn(
      { kind: "folder", platform: "kook", folderId: "f1" },
      { kind: "top", key: "kook:f:f2", platform: "kook", itemKind: "folder", id: "f2" },
      "into",
    ),
  ).toBe(false);
  expect(
    canDropOn(
      { kind: "folder", platform: "kook", folderId: "f1" },
      { kind: "member", platform: "kook", folderId: "f2", guildId: "k2" },
      "before",
    ),
  ).toBe(false);

  const soloOut = applyRailDrop(
    rail,
    { kind: "guild", platform: "kook", guildId: "k1", fromFolderId: "f1" },
    { kind: "top", key: "kook:f:f1", platform: "kook", itemKind: "folder", id: "f1" },
    "after",
  )!;
  expect(soloOut.nextKeys).toEqual(["kook:g:k1", "kook:f:f2"]);

  const movedFolder = applyRailDrop(
    rail,
    { kind: "folder", platform: "kook", folderId: "f2" },
    { kind: "top", key: "kook:f:f1", platform: "kook", itemKind: "folder", id: "f1" },
    "before",
  )!;
  expect(movedFolder.nextKeys).toEqual(["kook:f:f2", "kook:f:f1"]);

  const noop = applyRailDrop(
    rail,
    { kind: "folder", platform: "kook", folderId: "f1" },
    { kind: "top", key: "kook:f:f2", platform: "kook", itemKind: "folder", id: "f2" },
    "before",
  );
  expect(noop).toBeNull();
});

test("OOPZ 临时分组 ID 替换与解析", () => {
  expect(replaceFolderIdInOrder(["kook:g:k1", "oopz:f:new-1"], "oopz", "new-1", "abcd1234")).toEqual([
    "kook:g:k1",
    "oopz:f:abcd1234",
  ]);
  expect(
    resolveOopzCreatedFolderId(
      [
        { id: "real9999", name: "", color: null, guildIds: ["o1", "o2"] },
        { id: "", name: "", color: null, guildIds: ["o3"] },
      ],
      "new-1",
      ["o1", "o2"],
    ),
  ).toBe("real9999");
});
