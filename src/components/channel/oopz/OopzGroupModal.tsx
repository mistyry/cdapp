import { Show, createSignal, createUniqueId, onMount } from "solid-js";
import { api, errorText } from "../../../lib/api";
import { reloadChannels } from "../../../stores/session";
import Modal from "../../common/Modal";
import { OOPZ_NAME_MAX } from "./oopzChannelMeta";

export type OopzGroupModalSpec =
  | { mode: "create"; area: string }
  | { mode: "rename"; area: string; groupId: string; initialName: string };

export default function OopzGroupModal(p: {
  spec: OopzGroupModalSpec;
  onClose: () => void;
}) {
  let input!: HTMLInputElement;
  const titleId = createUniqueId();
  const isRename = () => p.spec.mode === "rename";
  const [name, setName] = createSignal(p.spec.mode === "rename" ? p.spec.initialName : "");
  const [saving, setSaving] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  onMount(() => {
    input.focus();
    if (isRename()) input.select();
  });

  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    if (saving()) return;
    const trimmed = name().trim();
    if (!trimmed) {
      setError("分类名称不能为空");
      return;
    }
    if ([...trimmed].length > OOPZ_NAME_MAX) {
      setError("分类名称超出长度限制");
      return;
    }
    setSaving(true);
    setError(null);
    try {
      if (p.spec.mode === "create") {
        await api.oopzGroupCreate(p.spec.area, trimmed);
      } else {
        await api.oopzGroupRename(p.spec.area, p.spec.groupId, trimmed);
      }
      await reloadChannels(p.spec.area);
      p.onClose();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal
      onClose={() => !saving() && p.onClose()}
      labelledby={titleId}
      dismissOutside={!saving()}
    >
      <form
        class="dialog cm-dialog"
        data-modal-kind={isRename() ? "oopz-group-rename" : "oopz-group-create"}
        onSubmit={(e) => void submit(e)}
      >
        <h3 id={titleId}>{isRename() ? "重命名分类" : "创建分类"}</h3>
        <div class="cm-scroll">
          <div class="cm-field">
            <div class="folder-field-head">
              <label class="field-label" for={`${titleId}-name`}>分类名称</label>
              <span class="folder-count">{[...name()].length}/{OOPZ_NAME_MAX}</span>
            </div>
            <input
              id={`${titleId}-name`}
              ref={input}
              class="dialog-input"
              type="text"
              maxLength={OOPZ_NAME_MAX}
              value={name()}
              disabled={saving()}
              data-cm-field="name"
              onInput={(e) => {
                setName(e.currentTarget.value);
                if (error()) setError(null);
              }}
            />
          </div>
        </div>
        <Show when={error()}>{(m) => <p class="dialog-error" role="alert">{m()}</p>}</Show>
        <div class="dialog-actions cm-actions">
          <button type="button" class="dialog-cancel" disabled={saving()} onClick={p.onClose}>
            取消
          </button>
          <button
            type="submit"
            class="dialog-primary"
            data-cm-submit="true"
            disabled={saving()}
          >
            {isRename() ? "保存" : "创建"}
          </button>
        </div>
      </form>
    </Modal>
  );
}
