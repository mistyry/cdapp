import { Show, createSignal, onMount } from "solid-js";
import { loadStorage, relocate, relocateDefault, storage } from "../../stores/storage";
import { Note, Section } from "./parts";

export default function StorageSettings() {
  const [confirm, setConfirm] = createSignal<null | "move" | "reset">(null);
  onMount(() => void loadStorage());
  const go = async () => {
    const kind = confirm();
    setConfirm(null);
    if (kind === "move") await relocate();
    else if (kind === "reset") await relocateDefault();
  };
  const titles = { move: "更改数据位置", reset: "恢复默认位置" };
  const bodies = { move: "迁移完成后应用将重启。", reset: "迁移完成后应用将重启。" };
  return (
    <>
      <Section
        title="数据位置"
        notes={
          <>
            <Show when={storage.busy}><Note>正在迁移数据。</Note></Show>
            <Show when={storage.error}>{(m) => <Note warn>{m()}</Note>}</Show>
          </>
        }
      >
        <div class="st-path" data-tip={storage.info?.root}>{storage.info?.root}</div>
        <div class="st-actions">
          <button class="st-btn" disabled={storage.busy} onClick={() => setConfirm("move")}>更改位置</button>
          <Show when={storage.info?.custom}>
            <button class="st-btn" disabled={storage.busy} onClick={() => setConfirm("reset")}>恢复默认位置</button>
          </Show>
        </div>
      </Section>
      <Show when={confirm()}>
        {(k) => (
          <div class="dialog-mask" onClick={(e) => e.target === e.currentTarget && setConfirm(null)} onKeyDown={(e) => e.key === "Escape" && setConfirm(null)}>
            <div class="dialog" role="alertdialog" aria-labelledby="storage-title">
              <h3 id="storage-title">{titles[k()]}</h3>
              <p>{bodies[k()]}</p>
              <div class="dialog-actions">
                <button class="dialog-cancel" onClick={() => setConfirm(null)}>取消</button>
                <button class="dialog-danger" ref={(el) => queueMicrotask(() => el.focus())} onClick={() => void go()}>继续</button>
              </div>
            </div>
          </div>
        )}
      </Show>
    </>
  );
}
