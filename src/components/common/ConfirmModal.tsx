import { Show, createSignal, createUniqueId, onMount } from "solid-js";
import { errorText } from "../../lib/api";
import Modal from "./Modal";

export default function ConfirmModal(p: {
  title: string;
  body?: string;
  confirmLabel: string;
  cancelLabel?: string;
  danger?: boolean;
  kind?: string;
  onConfirm: () => Promise<void> | void;
  onClose: () => void;
}) {
  let confirmBtn!: HTMLButtonElement;
  const titleId = createUniqueId();
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  onMount(() => {
    confirmBtn.focus();
  });

  const submit = async () => {
    if (busy()) return;
    setBusy(true);
    setError(null);
    try {
      await p.onConfirm();
      p.onClose();
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <Modal
      onClose={() => !busy() && p.onClose()}
      labelledby={titleId}
      alert={p.danger}
      dismissOutside={!busy()}
    >
      <div class="dialog cm-dialog confirm-dialog" data-modal-kind={p.kind ?? "confirm"}>
        <h3 id={titleId}>{p.title}</h3>
        <Show when={p.body}>
          {(b) => (
            <div class="cm-scroll">
              <p>{b()}</p>
            </div>
          )}
        </Show>
        <Show when={error()}>{(m) => <p class="dialog-error" role="alert">{m()}</p>}</Show>
        <div class="dialog-actions cm-actions">
          <button
            type="button"
            class="dialog-cancel"
            data-confirm-cancel="true"
            disabled={busy()}
            onClick={p.onClose}
          >
            {p.cancelLabel ?? "取消"}
          </button>
          <button
            ref={confirmBtn}
            type="button"
            class={p.danger ? "dialog-danger" : "dialog-primary"}
            data-confirm-ok="true"
            disabled={busy()}
            onClick={() => void submit()}
          >
            {p.confirmLabel}
          </button>
        </div>
      </div>
    </Modal>
  );
}
