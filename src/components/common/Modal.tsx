import { onCleanup, onMount, type JSX } from "solid-js";
import { closeUserCard } from "../../stores/userCard";

export default function Modal(p: { children: JSX.Element; onClose: () => void; class?: string; label?: string; labelledby?: string; alert?: boolean; dismissOutside?: boolean }) {
  let dialog!: HTMLDialogElement;
  const back = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  onMount(() => {
    closeUserCard(false);
    dialog.showModal();
  });
  onCleanup(() => {
    dialog.close();
    if (back?.isConnected) back.focus();
  });
  return (
    <dialog ref={dialog} class={p.class ?? "dialog-mask"} role={p.alert ? "alertdialog" : "dialog"} aria-modal="true" aria-label={p.label} aria-labelledby={p.labelledby}
      onCancel={(e) => { e.preventDefault(); p.onClose(); }}
      onClick={(e) => p.dismissOutside && e.target === e.currentTarget && p.onClose()}>
      {p.children}
    </dialog>
  );
}
