import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import solid from "vite-plugin-solid";

const host = process.env.TAURI_DEV_HOST;
const rootDir = path.dirname(fileURLToPath(import.meta.url)).replace(/\\/g, "/");
const rootPrefix = rootDir.endsWith("/") ? rootDir : `${rootDir}/`;
const watchAllowed = new Set(["src", "public", "index.html", "package.json", "vite.config.ts", "tsconfig.json"]);

function ignoreNonFrontend(filePath: string): boolean {
  const norm = filePath.replace(/\\/g, "/");
  if (norm === rootDir || !norm.startsWith(rootPrefix)) return false;
  const top = norm.slice(rootPrefix.length).split("/")[0];
  if (!top || watchAllowed.has(top) || top.startsWith(".env")) return false;
  return true;
}

export default defineConfig(() => ({
  plugins: [solid()],
  clearScreen: false,
  optimizeDeps: {
    entries: ["index.html"],
  },
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**", ignoreNonFrontend],
    },
  },
}));
