import { expect, test } from "bun:test";
import { readFileSync } from "node:fs";

const read = (name: string) => readFileSync(new URL("../../../" + name, import.meta.url), "utf8");
const json = (name: string) => JSON.parse(read(name));
const commands = (name: string): string[] => json("src-tauri/permissions/" + name + ".json").permission.flatMap((p: { commands: { allow: string[] } }) => p.commands.allow);

test("所有注册命令都受应用权限清单约束", () => {
  const registered = [...read("src-tauri/src/lib.rs").matchAll(/^\s*commands::(\w+),$/gm)].map((m) => m[1]!);
  const allowed = new Set([...commands("main"), ...commands("pip")]);
  expect(registered.length).toBeGreaterThan(0);
  expect([...allowed].sort()).toEqual(registered.sort());
  expect(read("src-tauri/build.rs")).toContain('AppManifest::new().permissions_path_pattern("./permissions/*.json")');
});

test("悬浮窗仅允许解码画面与读取主题的应用命令", () => {
  expect(commands("pip").sort()).toEqual(["theme_preferences", "watch_key_frame", "watch_pip_current", "watch_pip_ratio", "watch_redirect"]);
  const view = read("src/components/layout/PipView.tsx");
  const used = [...view.matchAll(/api\.(\w+)\(/g)].map((m) => m[1]!.replace(/[A-Z]/g, (c) => "_" + c.toLowerCase()));
  expect([...new Set([...used, "theme_preferences"])].sort()).toEqual(commands("pip").sort());
  for (const [file, window, permission] of [["default", "main", "main-commands"], ["pip", "pip", "pip-commands"]]) {
    const capability = json("src-tauri/capabilities/" + file + ".json");
    expect(capability.windows).toEqual([window]);
    expect(capability.remote).toBeUndefined();
    expect(capability.permissions.filter((p: string) => p.endsWith("-commands"))).toEqual([permission]);
  }
  expect(commands("pip")).not.toContain("set_theme_mode");
  expect(commands("main")).not.toContain("watch_pip_current");
  expect(commands("main")).not.toContain("watch_pip_ratio");
});
