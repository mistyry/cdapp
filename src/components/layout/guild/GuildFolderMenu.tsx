import { Show, createEffect, createSignal, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import type { Platform } from "../../../lib/api";
import { isTempFolderId } from "../../../lib/guildRail";

export type FolderMenuTarget = {
  platform: Platform;
  folderId: string;
  name: string;
  color: number | null;
};

export default function GuildFolderMenu(p: {
  x: number;
  y: number;
  folder: FolderMenuTarget | null;
  canExpandAll: boolean;
  canCollapseAll: boolean;
  onSettings: (folder: FolderMenuTarget) => void;
  onDissolve: (folder: FolderMenuTarget) => void;
  onExpandAll: () => void;
  onCollapseAll: () => void;
  onClose: () => void;
}) {
  let root!: HTMLDivElement;
  const back = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const [pos, setPos] = createSignal({ x: p.x, y: p.y });
  const temp = () => Boolean(p.folder && isTempFolderId(p.folder.folderId));

  const items = () => Array.from(root.querySelectorAll<HTMLButtonElement>('button[role="menuitem"]:not(:disabled)'));

  const place = (x: number, y: number) => {
    if (!root) return;
    const r = root.getBoundingClientRect();
    setPos({
      x: Math.max(8, Math.min(x, innerWidth - r.width - 8)),
      y: Math.max(8, Math.min(y, innerHeight - r.height - 8)),
    });
  };

  const restoreFocus = () => {
    if (back?.isConnected) back.focus();
  };

  onMount(() => {
    place(p.x, p.y);
    items()[0]?.focus();
  });

  createEffect(() => {
    const x = p.x;
    const y = p.y;
    void p.folder?.folderId;
    queueMicrotask(() => place(x, y));
  });

  const onDown = (e: PointerEvent) => {
    const t = e.target as Element;
    if (!root.contains(t)) p.onClose();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      p.onClose();
      restoreFocus();
      return;
    }
    const list = items();
    if (!list.length) return;
    const cur = list.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === "ArrowDown") {
      e.preventDefault();
      list[(cur + 1) % list.length]?.focus();
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      list[(cur - 1 + list.length) % list.length]?.focus();
    } else if (e.key === "Home") {
      e.preventDefault();
      list[0]?.focus();
    } else if (e.key === "End") {
      e.preventDefault();
      list[list.length - 1]?.focus();
    }
  };
  document.addEventListener("pointerdown", onDown, true);
  document.addEventListener("keydown", onKey, true);
  window.addEventListener("blur", p.onClose);
  onCleanup(() => {
    document.removeEventListener("pointerdown", onDown, true);
    document.removeEventListener("keydown", onKey, true);
    window.removeEventListener("blur", p.onClose);
  });

  const act = (fn: () => void, restore = false) => {
    p.onClose();
    fn();
    if (restore) restoreFocus();
  };

  return (
    <Portal>
      <div
        class="member-menu guild-folder-menu"
        ref={root}
        role="menu"
        aria-label={p.folder ? p.folder.name || "文件夹操作" : "文件夹操作"}
        style={{ left: `${pos().x}px`, top: `${pos().y}px` }}
        onContextMenu={(e) => e.preventDefault()}
      >
        <Show when={p.folder}>
          {(f) => (
            <>
              <button
                class="audio-item"
                role="menuitem"
                disabled={temp()}
                onClick={() => act(() => p.onSettings(f()))}
              >
                <span class="audio-name">文件夹设置</span>
              </button>
              <button
                class="audio-item danger"
                role="menuitem"
                disabled={temp()}
                onClick={() => act(() => p.onDissolve(f()), true)}
              >
                <span class="audio-name">解散文件夹</span>
              </button>
              <Show when={p.canExpandAll || p.canCollapseAll}>
                <div class="menu-sep" role="separator" />
              </Show>
            </>
          )}
        </Show>
        <Show when={p.canExpandAll}>
          <button class="audio-item" role="menuitem" onClick={() => act(p.onExpandAll, true)}>
            <span class="audio-name">展开所有文件夹</span>
          </button>
        </Show>
        <Show when={p.canCollapseAll}>
          <button class="audio-item" role="menuitem" onClick={() => act(p.onCollapseAll, true)}>
            <span class="audio-name">折叠所有文件夹</span>
          </button>
        </Show>
      </div>
    </Portal>
  );
}
