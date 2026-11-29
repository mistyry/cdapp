import { createEffect, createSignal, onCleanup, onMount, type JSX } from "solid-js";
import { Portal } from "solid-js/web";
import { closeUserCard, onUserCardOpen } from "../../stores/userCard";

export default function ContextMenu(p: {
  x: number;
  y: number;
  label: string;
  class?: string;
  menuKind?: string;
  repositionKey?: string;
  onClose: () => void;
  children: JSX.Element;
}) {
  let root!: HTMLDivElement;
  const back = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  const [pos, setPos] = createSignal({ x: p.x, y: p.y });

  const items = () =>
    Array.from(root.querySelectorAll<HTMLButtonElement>('button[role="menuitem"]:not(:disabled)'));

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
    closeUserCard(false);
    place(p.x, p.y);
    items()[0]?.focus();
  });

  createEffect(() => {
    const x = p.x;
    const y = p.y;
    void p.repositionKey;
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
  const offCard = onUserCardOpen(p.onClose);
  onCleanup(() => {
    document.removeEventListener("pointerdown", onDown, true);
    document.removeEventListener("keydown", onKey, true);
    window.removeEventListener("blur", p.onClose);
    offCard();
  });

  return (
    <Portal>
      <div
        class={p.class ? `member-menu ${p.class}` : "member-menu"}
        ref={root}
        role="menu"
        aria-label={p.label}
        data-menu-kind={p.menuKind}
        style={{ left: `${pos().x}px`, top: `${pos().y}px` }}
        onContextMenu={(e) => e.preventDefault()}
      >
        {p.children}
      </div>
    </Portal>
  );
}
