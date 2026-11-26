import { For, Show, createSignal, onMount } from "solid-js";
import Check from "lucide-solid/icons/check";
import type { Platform } from "../../../lib/api";
import {
  folderColorHex,
  KOOK_FOLDER_COLORS,
  KOOK_FOLDER_DEFAULT_COLOR,
  MAX_FOLDER_NAME,
  parseHexColor,
} from "../../../lib/guildRail";
import Modal from "../../common/Modal";

const COLOR_LABEL = ["淡紫", "珊瑚红", "洋红", "天蓝", "翠绿"] as const;

export default function GuildFolderModal(p: {
  platform: Platform;
  folderId: string;
  initialName: string;
  initialColor: number | null;
  onSave: (name: string, color: number | null) => Promise<string | null>;
  onClose: () => void;
}) {
  let input!: HTMLInputElement;
  const [name, setName] = createSignal(p.initialName);
  const [color, setColor] = createSignal<number>(
    p.initialColor != null && p.initialColor >= 0 && p.initialColor <= 0xffffff
      ? p.initialColor
      : KOOK_FOLDER_DEFAULT_COLOR,
  );
  const [saving, setSaving] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);
  const limit = () => MAX_FOLDER_NAME[p.platform];
  const isPreset = () => (KOOK_FOLDER_COLORS as readonly number[]).includes(color());

  onMount(() => {
    input.focus();
    input.select();
  });

  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    if (saving()) return;
    setSaving(true);
    setError(null);
    const err = await p.onSave(name(), p.platform === "kook" ? color() : null);
    setSaving(false);
    if (err) setError(err);
    else p.onClose();
  };

  return (
    <Modal onClose={() => !saving() && p.onClose()} labelledby="folder-settings-title" dismissOutside>
      <form class="dialog folder-dialog" onSubmit={(e) => void submit(e)}>
        <h3 id="folder-settings-title">文件夹设置</h3>
        <div class="folder-field">
          <div class="folder-field-head">
            <label class="field-label" for="folder-name-input">文件夹名称</label>
            <span class="folder-count">{[...name()].length}/{limit()}</span>
          </div>
          <input
            id="folder-name-input"
            ref={input}
            class="dialog-input"
            type="text"
            maxLength={limit()}
            placeholder="未命名文件夹"
            value={name()}
            disabled={saving()}
            onInput={(e) => {
              setName(e.currentTarget.value);
              if (error()) setError(null);
            }}
          />
        </div>
        <Show when={p.platform === "kook"}>
          <div class="folder-field">
            <div class="field-label">文件夹颜色</div>
            <div class="folder-colors">
              <For each={KOOK_FOLDER_COLORS}>
                {(c, idx) => (
                  <button
                    type="button"
                    class="folder-swatch"
                    classList={{ active: color() === c }}
                    style={{ background: folderColorHex(c) }}
                    aria-label={COLOR_LABEL[idx()] ?? folderColorHex(c)}
                    aria-pressed={color() === c}
                    disabled={saving()}
                    onClick={() => setColor(c)}
                  >
                    <Show when={color() === c}><Check size={14} stroke-width={3} /></Show>
                  </button>
                )}
              </For>
              <label class="folder-swatch folder-color-custom" classList={{ active: !isPreset() }} aria-label="自定义颜色">
                <span class="folder-color-dot" style={{ background: folderColorHex(color()) }} />
                <input
                  type="color"
                  value={folderColorHex(color())}
                  disabled={saving()}
                  aria-label="自定义颜色"
                  onInput={(e) => {
                    const parsed = parseHexColor(e.currentTarget.value);
                    if (parsed != null) setColor(parsed);
                  }}
                />
              </label>
            </div>
          </div>
        </Show>
        <Show when={error()}>{(m) => <p class="dialog-error" role="alert">{m()}</p>}</Show>
        <div class="dialog-actions">
          <button type="button" class="dialog-cancel" disabled={saving()} onClick={p.onClose}>取消</button>
          <button type="submit" class="dialog-primary" disabled={saving()}>保存</button>
        </div>
      </form>
    </Modal>
  );
}
