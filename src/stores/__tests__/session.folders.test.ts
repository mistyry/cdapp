import { beforeAll, beforeEach, expect, test } from "bun:test";
import {
  auto,
  calls,
  flush,
  hold,
  installSessionMocks,
  release,
  resetOopzSession,
  sysEv,
} from "./helpers/sessionFixture";

installSessionMocks();

const {
  session,
  setSession,
  enter,
  setOopzSession,
  enterWorkspace,
  logout,
  commitRailDrop,
  currentUnifiedRail,
  dissolveFolder,
  updateFolderSettings,
  toggleFolderOpen,
  expandAllFolders,
  collapseAllFolders,
  onEvent,
} = await import("../session");
const { Perm } = await import("../../lib/perms");

const PERMS = Perm.VIEW | Perm.SEND;

beforeAll(() => installSessionMocks());
beforeEach(() => resetOopzSession(logout, PERMS));

async function bootDual(savedRail: string[] = []) {
  auto.me = () => ({ id: "k1", username: "kooker" });
  auto.guilds = ({ platform } = {}) =>
    platform === "oopz"
      ? [
          { id: "og1", name: "O1", icon: "" },
          { id: "og2", name: "O2", icon: "" },
        ]
      : [
          { id: "kg1", name: "K1", icon: "" },
          { id: "kg2", name: "K2", icon: "" },
        ];
  auto.guild_folders = () => [
    { id: "", name: "", color: null, guild_ids: ["kg1"] },
    { id: "", name: "", color: null, guild_ids: ["kg2"] },
  ];
  auto.rail_order = () => savedRail;
  await enter({ id: "k1", username: "kooker" });
  setOopzSession({ uid: "o1", pid: "1001", name: "oopzer", avatar: "" });
  await enterWorkspace();
  await flush();
  await flush();
  calls.length = 0;
}

test("双登读取跨平台排序索引，纯跨平台拖拽零远端请求且仅写本地索引", async () => {
  await bootDual(["oopz:g:og1", "kook:g:kg1", "oopz:g:og2", "kook:g:kg2"]);
  expect(currentUnifiedRail().map((x) => x.key)).toEqual([
    "oopz:g:og1",
    "kook:g:kg1",
    "oopz:g:og2",
    "kook:g:kg2",
  ]);

  const ok = await commitRailDrop(
    { kind: "guild", platform: "kook", guildId: "kg1", fromFolderId: null },
    { kind: "top", key: "oopz:g:og1", platform: "oopz", itemKind: "guild", id: "og1" },
    "before",
  );
  expect(ok).toBe(true);
  expect(currentUnifiedRail().map((x) => x.key)).toEqual([
    "kook:g:kg1",
    "oopz:g:og1",
    "oopz:g:og2",
    "kook:g:kg2",
  ]);
  expect(calls.filter((c) => c.cmd === "sort_guilds")).toEqual([]);
  expect(calls.find((c) => c.cmd === "set_rail_order")?.args).toEqual({
    scope: "k:k1|o:o1",
    order: ["kook:g:kg1", "oopz:g:og1", "oopz:g:og2", "kook:g:kg2"],
  });
});

test("OOPZ 合组迁移临时分组 ID 到服务端真实 ID，并同步更新展开状态与跨平台索引", async () => {
  await bootDual(["kook:g:kg1", "oopz:g:og1", "kook:g:kg2", "oopz:g:og2"]);
  hold.add("sort_guilds");
  const pendingDrop = commitRailDrop(
    { kind: "guild", platform: "oopz", guildId: "og2", fromFolderId: null },
    { kind: "top", key: "oopz:g:og1", platform: "oopz", itemKind: "guild", id: "og1" },
    "into",
    { now: 1700000123 },
  );
  await flush();

  expect(session.oopzFolders?.some((f) => f.id === "new-1700000123")).toBe(true);
  expect(session.railOrder).toContain("oopz:f:new-1700000123");
  toggleFolderOpen("oopz", "new-1700000123");
  expect(session.openFolders.oopz).toEqual(["new-1700000123"]);
  expect(await updateFolderSettings("oopz", "new-1700000123", "测试", null)).toBe("分组正在同步");

  release("sort_guilds", [{ id: "realhex001", name: "", color: null, guildIds: ["og1", "og2"] }]);
  expect(await pendingDrop).toBe(true);
  hold.clear();

  expect(session.oopzFolders).toEqual([{ id: "realhex001", name: "", color: null, guildIds: ["og1", "og2"] }]);
  expect(session.openFolders.oopz).toEqual(["realhex001"]);
  expect(session.railOrder).toEqual(["kook:g:kg1", "oopz:f:realhex001", "kook:g:kg2"]);
  const lastOrderCall = calls.filter((c) => c.cmd === "set_rail_order").slice(-1)[0];
  expect(lastOrderCall?.args.order).toEqual(["kook:g:kg1", "oopz:f:realhex001", "kook:g:kg2"]);

  auto.update_guild_folder = ({ folderId, name, folders }) =>
    folders.map((f: any) => (f.id === folderId ? { ...f, name } : f));
  expect(await updateFolderSettings("oopz", "realhex001", "123456789012345678901", null)).toBe("文件夹名称最多 20 个字符");
  expect(await updateFolderSettings("oopz", "realhex001", "我的域组", 0xff8080)).toBeNull();
  expect(calls.find((c) => c.cmd === "update_guild_folder")?.args).toMatchObject({
    folderId: "realhex001",
    name: "我的域组",
    color: null,
    platform: "oopz",
  });
  expect(session.oopzFolders?.[0].name).toBe("我的域组");
});

test("KOOK 排序失败回滚乐观状态，成功解散与全展开折叠生效", async () => {
  await bootDual();
  auto.sort_guilds = () => Promise.reject({ kind: "rejected", message: "服务端拒绝" });
  const failed = await commitRailDrop(
    { kind: "guild", platform: "kook", guildId: "kg2", fromFolderId: null },
    { kind: "top", key: "kook:g:kg1", platform: "kook", itemKind: "guild", id: "kg1" },
    "into",
    { rand: () => 0.1 },
  );
  expect(failed).toBe(false);
  expect(session.error).toBe("服务端拒绝");
  expect(session.folders?.every((f) => f.id === "")).toBe(true);

  auto.sort_guilds = ({ folders }) => folders;
  const ok = await commitRailDrop(
    { kind: "guild", platform: "kook", guildId: "kg2", fromFolderId: null },
    { kind: "top", key: "kook:g:kg1", platform: "kook", itemKind: "guild", id: "kg1" },
    "into",
    { rand: () => 0.1 },
  );
  expect(ok).toBe(true);
  const fid = session.folders?.find((f) => f.id)?.id ?? "";
  expect(fid).not.toBe("");

  expandAllFolders();
  expect(session.openFolders.kook).toEqual([fid]);
  collapseAllFolders();
  expect(session.openFolders.kook).toEqual([]);
  toggleFolderOpen("kook", fid);
  expect(session.openFolders.kook).toEqual([fid]);

  expect(await dissolveFolder("kook", fid)).toBe(true);
  expect(session.folders?.every((f) => f.id === "")).toBe(true);
  expect(session.openFolders.kook).toEqual([]);
});

test("KOOK guild_folders_updated 实时更新并保留跨平台顺序，且文件夹加载失败时保护远端状态", async () => {
  await bootDual(["oopz:g:og1", "kook:g:kg1", "kook:g:kg2", "oopz:g:og2"]);
  toggleFolderOpen("kook", "stale-folder");

  onEvent(
    sysEv("guild_folders_updated", {
      folders: [
        { id: "f99", name: "远端组", color: 0xff8080, guild_ids: ["kg2", "kg1"] },
      ],
    }),
  );
  expect(session.folders).toEqual([{ id: "f99", name: "远端组", color: 0xff8080, guildIds: ["kg2", "kg1"] }]);
  expect(session.openFolders.kook).toEqual([]);
  expect(currentUnifiedRail().map((x) => x.key)).toEqual(["oopz:g:og1", "kook:f:f99", "oopz:g:og2"]);

  setSession("foldersFailed", true);
  expect(await dissolveFolder("kook", "f99")).toBe(false);
  expect(session.error).toBe("请先重新加载服务器文件夹");
});

test("重叠的连续拖拽全部失败时回滚到最后一次服务端确认状态，且索引写入按序串行", async () => {
  await bootDual(["kook:g:kg1", "kook:g:kg2", "oopz:g:og1", "oopz:g:og2"]);
  const orderWrites: string[][] = [];
  let releaseFirstWrite: (() => void) | null = null;
  auto.set_rail_order = ({ order }) => {
    orderWrites.push([...order]);
    if (orderWrites.length === 1) {
      return new Promise<void>((resolve) => {
        releaseFirstWrite = resolve;
      });
    }
    return null;
  };
  hold.add("sort_guilds");
  const d1 = commitRailDrop(
    { kind: "guild", platform: "kook", guildId: "kg2", fromFolderId: null },
    { kind: "top", key: "kook:g:kg1", platform: "kook", itemKind: "guild", id: "kg1" },
    "before",
  );
  await flush();
  const d2 = commitRailDrop(
    { kind: "guild", platform: "kook", guildId: "kg1", fromFolderId: null },
    { kind: "top", key: "kook:g:kg2", platform: "kook", itemKind: "guild", id: "kg2" },
    "into",
    { rand: () => 0.3 },
  );
  await flush();

  expect(orderWrites.length).toBe(1);
  releaseFirstWrite!();
  await flush();
  await flush();
  expect(orderWrites.length).toBe(2);

  release("sort_guilds", Promise.reject({ kind: "rejected", message: "失败1" }));
  release("sort_guilds", Promise.reject({ kind: "rejected", message: "失败2" }));
  expect(await Promise.all([d1, d2])).toEqual([false, false]);
  hold.clear();

  expect(session.folders).toEqual([
    { id: "", name: "", color: null, guildIds: ["kg1"] },
    { id: "", name: "", color: null, guildIds: ["kg2"] },
  ]);
  expect(session.railOrder).toEqual(["kook:g:kg1", "kook:g:kg2", "oopz:g:og1", "oopz:g:og2"]);
});
