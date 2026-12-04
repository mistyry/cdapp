/* @refresh reload */
import { render } from "solid-js/web";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { initBackdrop, initTheme } from "./stores/theme";
import { platform } from "./lib/platform";
import "./styles/theme.css";
import "./styles/layout.css";

const pip = new URLSearchParams(location.search).has("pip");

const isFileDrag = (e: DragEvent) => [...(e.dataTransfer?.types ?? [])].includes("Files");
for (const type of ["dragover", "drop"] as const) {
  window.addEventListener(type, (e) => {
    if (isFileDrag(e)) e.preventDefault();
  });
}

if (platform === "macos" || platform === "windows") document.documentElement.dataset.platform = platform;
if (pip) {
  document.documentElement.dataset.pip = "";
} else {
  initBackdrop();
}

const root = document.getElementById("root") as HTMLElement;
void initTheme().then(async () => {
  if (pip) {
    const { default: PipView } = await import("./components/layout/PipView");
    render(() => <PipView />, root);
  } else {
    try {
      const { default: App } = await import("./App");
      render(() => <App />, root);
    } finally {
      requestAnimationFrame(() => { void getCurrentWindow().show(); });
    }
  }
});

document.addEventListener("dragstart", (e) => {
  if (e.target instanceof Element && e.target.closest("img, svg, a")) e.preventDefault();
});
