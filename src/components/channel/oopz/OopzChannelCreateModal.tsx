import { For, Show, createMemo, createSignal, createUniqueId, onMount } from "solid-js";
import ChevronDown from "lucide-solid/icons/chevron-down";
import { api, errorText, type OopzChannelType } from "../../../lib/api";
import { guildById, loadAccess, reloadChannels } from "../../../stores/session";
import Modal from "../../common/Modal";
import { ArticleIcon, KookHash, VoiceIcon } from "../../common/icons";
import {
  OOPZ_NAME_MAX,
  OOPZ_VOICE_LIMIT_DEFAULT,
  OOPZ_VOICE_LIMIT_MAX,
  OOPZ_VOICE_LIMIT_MIN,
} from "./oopzChannelMeta";

export type OopzChannelCreateSpec =
  | { mode: "create"; area: string; defaultGroupId: string | null }
  | { mode: "copy"; area: string; channelId: string; sourceName: string };

const TYPE_OPTIONS: ReadonlyArray<{ value: OopzChannelType; label: string }> = [
  { value: "TEXT", label: "文字频道" },
  { value: "VOICE", label: "语音频道" },
  { value: "ARTICLE", label: "帖子频道" },
];

function initialCopyName(source: string): string {
  const chars = [...source.trim()];
  const suffix = " 副本";
  const maxBase = Math.max(1, OOPZ_NAME_MAX - [...suffix].length);
  return `${chars.slice(0, maxBase).join("")}${suffix}`;
}

export default function OopzChannelCreateModal(p: {
  spec: OopzChannelCreateSpec;
  onClose: () => void;
}) {
  let input!: HTMLInputElement;
  const titleId = createUniqueId();
  const isCopy = () => p.spec.mode === "copy";

  const [type, setType] = createSignal<OopzChannelType>("TEXT");
  const [name, setName] = createSignal(
    p.spec.mode === "copy" ? initialCopyName(p.spec.sourceName) : "",
  );
  const [groupId, setGroupId] = createSignal(
    p.spec.mode === "create" ? (p.spec.defaultGroupId ?? "") : "",
  );
  const [maxMember, setMaxMember] = createSignal(OOPZ_VOICE_LIMIT_DEFAULT);
  const [saving, setSaving] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  const categories = createMemo(() =>
    (guildById(p.spec.area)?.groups ?? []).filter((g) => !g.loose),
  );

  onMount(() => {
    input.focus();
    if (isCopy()) input.select();
  });

  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    if (saving()) return;
    const trimmed = name().trim();
    if (!trimmed) {
      setError("频道名称不能为空");
      return;
    }
    if ([...trimmed].length > OOPZ_NAME_MAX) {
      setError("频道名称超出长度限制");
      return;
    }
    if (!isCopy() && type() === "VOICE") {
      const lim = maxMember();
      if (!Number.isInteger(lim) || lim < OOPZ_VOICE_LIMIT_MIN || lim > OOPZ_VOICE_LIMIT_MAX) {
        setError("人数上限须在 1 至 100 之间");
        return;
      }
    }

    setSaving(true);
    setError(null);
    try {
      if (p.spec.mode === "create") {
        await api.oopzChannelCreate({
          area: p.spec.area,
          name: trimmed,
          type: type(),
          groupId: groupId() || null,
          ...(type() === "VOICE" ? { maxMember: maxMember() } : {}),
        });
        await reloadChannels(p.spec.area);
      } else {
        await api.oopzChannelCopy(p.spec.area, p.spec.channelId, trimmed);
        await Promise.all([reloadChannels(p.spec.area), loadAccess(p.spec.area, true)]);
      }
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
        data-modal-kind={isCopy() ? "oopz-channel-copy" : "oopz-channel-create"}
        onSubmit={(e) => void submit(e)}
      >
        <h3 id={titleId}>{isCopy() ? "复制频道" : "创建频道"}</h3>

        <div class="cm-scroll">
          <Show when={!isCopy()}>
            <div class="cm-field">
              <div class="field-label">频道类型</div>
              <div class="cm-kind-grid cm-kind-3" role="radiogroup" aria-label="频道类型">
                <For each={TYPE_OPTIONS}>
                  {(opt) => (
                    <button
                      type="button"
                      role="radio"
                      class="cm-kind-opt"
                      aria-checked={type() === opt.value}
                      data-kind-option={opt.value}
                      disabled={saving()}
                      onClick={() => setType(opt.value)}
                    >
                      <span class="cm-kind-icon">
                        {opt.value === "TEXT" ? (
                          <KookHash size={16} />
                        ) : opt.value === "VOICE" ? (
                          <VoiceIcon size={16} />
                        ) : (
                          <ArticleIcon size={16} />
                        )}
                      </span>
                      <span>{opt.label}</span>
                    </button>
                  )}
                </For>
              </div>
            </div>
          </Show>

          <div class="cm-field">
            <div class="folder-field-head">
              <label class="field-label" for={`${titleId}-name`}>频道名称</label>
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

          <Show when={!isCopy()}>
            <div class="cm-field">
              <label class="field-label" for={`${titleId}-group`}>所属分类</label>
              <div class="cm-select">
                <select
                  id={`${titleId}-group`}
                  value={groupId()}
                  disabled={saving()}
                  data-cm-field="group"
                  onChange={(e) => setGroupId(e.currentTarget.value)}
                >
                  <option value="">无分类</option>
                  <For each={categories()}>
                    {(cat) => <option value={cat.id}>{cat.name}</option>}
                  </For>
                </select>
                <ChevronDown size={16} class="cm-select-arrow" />
              </div>
            </div>

            <Show when={type() === "VOICE"}>
              <div class="cm-field">
                <div class="folder-field-head">
                  <label class="field-label" for={`${titleId}-limit`}>人数上限</label>
                  <span class="folder-count">1 至 100</span>
                </div>
                <input
                  id={`${titleId}-limit`}
                  class="dialog-input"
                  type="number"
                  min={OOPZ_VOICE_LIMIT_MIN}
                  max={OOPZ_VOICE_LIMIT_MAX}
                  value={String(maxMember())}
                  disabled={saving()}
                  data-cm-field="limit"
                  onInput={(e) => {
                    const n = Number(e.currentTarget.value);
                    setMaxMember(Number.isFinite(n) ? Math.trunc(n) : OOPZ_VOICE_LIMIT_DEFAULT);
                  }}
                />
              </div>
            </Show>
          </Show>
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
            {isCopy() ? "复制" : "创建"}
          </button>
        </div>
      </form>
    </Modal>
  );
}
