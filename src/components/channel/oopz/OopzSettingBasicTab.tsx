import { For, Show, createSignal } from "solid-js";
import ChevronDown from "lucide-solid/icons/chevron-down";
import Eye from "lucide-solid/icons/eye";
import EyeOff from "lucide-solid/icons/eye-off";
import {
  OOPZ_GAP_OPTIONS,
  OOPZ_NAME_MAX,
  OOPZ_PASSWORD_MAX,
  OOPZ_VOICE_DELAY_OPTIONS,
  OOPZ_VOICE_LIMIT_DEFAULT,
  OOPZ_VOICE_LIMIT_MAX,
  OOPZ_VOICE_LIMIT_MIN,
  OOPZ_VOICE_QUALITY_OPTIONS,
} from "./oopzChannelMeta";

export default function OopzSettingBasicTab(p: {
  titleId: string;
  channelType: "TEXT" | "VOICE" | "ARTICLE";
  saving: boolean;
  name: string;
  onName: (v: string) => void;
  textGapSecond: number;
  onTextGapSecond: (v: number) => void;
  articleGapSecond: number;
  onArticleGapSecond: (v: number) => void;
  commentGapSecond: number;
  onCommentGapSecond: (v: number) => void;
  maxMember: number;
  onMaxMember: (v: number) => void;
  voiceQuality: string;
  onVoiceQuality: (v: string) => void;
  voiceDelay: string;
  onVoiceDelay: (v: string) => void;
  hasPassword: boolean;
  onToggleHasPassword: () => void;
  password: string;
  onPassword: (v: string) => void;
}) {
  const [showPw, setShowPw] = createSignal(false);
  return (
    <>
      <div class="cm-field">
        <div class="folder-field-head">
          <label class="field-label" for={`${p.titleId}-name`}>频道名称</label>
          <span class="folder-count">{[...p.name].length}/{OOPZ_NAME_MAX}</span>
        </div>
        <input
          id={`${p.titleId}-name`}
          class="dialog-input"
          type="text"
          maxLength={OOPZ_NAME_MAX}
          value={p.name}
          disabled={p.saving}
          data-cm-field="name"
          onInput={(e) => p.onName(e.currentTarget.value)}
        />
      </div>

      <Show when={p.channelType === "TEXT" || p.channelType === "VOICE"}>
        <div class="cm-field">
          <label class="field-label" for={`${p.titleId}-tgap`}>发言间隔</label>
          <div class="cm-select">
            <select
              id={`${p.titleId}-tgap`}
              value={String(p.textGapSecond)}
              disabled={p.saving}
              data-cm-field="text-gap"
              onChange={(e) => p.onTextGapSecond(Number(e.currentTarget.value))}
            >
              <For each={OOPZ_GAP_OPTIONS}>
                {(opt) => <option value={String(opt.value)}>{opt.label}</option>}
              </For>
            </select>
            <ChevronDown size={16} class="cm-select-arrow" />
          </div>
        </div>
      </Show>

      <Show when={p.channelType === "ARTICLE"}>
        <div class="cm-row-2">
          <div class="cm-field">
            <label class="field-label" for={`${p.titleId}-agap`}>发帖间隔</label>
            <div class="cm-select">
              <select
                id={`${p.titleId}-agap`}
                value={String(p.articleGapSecond)}
                disabled={p.saving}
                data-cm-field="article-gap"
                onChange={(e) => p.onArticleGapSecond(Number(e.currentTarget.value))}
              >
                <For each={OOPZ_GAP_OPTIONS}>
                  {(opt) => <option value={String(opt.value)}>{opt.label}</option>}
                </For>
              </select>
              <ChevronDown size={16} class="cm-select-arrow" />
            </div>
          </div>
          <div class="cm-field">
            <label class="field-label" for={`${p.titleId}-cgap`}>评论间隔</label>
            <div class="cm-select">
              <select
                id={`${p.titleId}-cgap`}
                value={String(p.commentGapSecond)}
                disabled={p.saving}
                data-cm-field="comment-gap"
                onChange={(e) => p.onCommentGapSecond(Number(e.currentTarget.value))}
              >
                <For each={OOPZ_GAP_OPTIONS}>
                  {(opt) => <option value={String(opt.value)}>{opt.label}</option>}
                </For>
              </select>
              <ChevronDown size={16} class="cm-select-arrow" />
            </div>
          </div>
        </div>
      </Show>

      <Show when={p.channelType === "VOICE"}>
        <div class="cm-field">
          <div class="folder-field-head">
            <label class="field-label" for={`${p.titleId}-limit`}>人数上限</label>
            <span class="folder-count">1 至 100</span>
          </div>
          <input
            id={`${p.titleId}-limit`}
            class="dialog-input"
            type="number"
            min={OOPZ_VOICE_LIMIT_MIN}
            max={OOPZ_VOICE_LIMIT_MAX}
            value={String(p.maxMember)}
            disabled={p.saving}
            data-cm-field="limit"
            onInput={(e) => {
              const n = Number(e.currentTarget.value);
              p.onMaxMember(Number.isFinite(n) ? Math.trunc(n) : OOPZ_VOICE_LIMIT_DEFAULT);
            }}
          />
        </div>

        <div class="cm-row-2">
          <div class="cm-field">
            <label class="field-label" for={`${p.titleId}-vq`}>音质</label>
            <div class="cm-select">
              <select
                id={`${p.titleId}-vq`}
                value={p.voiceQuality}
                disabled={p.saving}
                data-cm-field="voice-quality"
                onChange={(e) => p.onVoiceQuality(e.currentTarget.value)}
              >
                <For each={OOPZ_VOICE_QUALITY_OPTIONS}>
                  {(opt) => <option value={opt.value}>{opt.label}</option>}
                </For>
              </select>
              <ChevronDown size={16} class="cm-select-arrow" />
            </div>
          </div>
          <div class="cm-field">
            <label class="field-label" for={`${p.titleId}-vd`}>延迟模式</label>
            <div class="cm-select">
              <select
                id={`${p.titleId}-vd`}
                value={p.voiceDelay}
                disabled={p.saving}
                data-cm-field="voice-delay"
                onChange={(e) => p.onVoiceDelay(e.currentTarget.value)}
              >
                <For each={OOPZ_VOICE_DELAY_OPTIONS}>
                  {(opt) => <option value={opt.value}>{opt.label}</option>}
                </For>
              </select>
              <ChevronDown size={16} class="cm-select-arrow" />
            </div>
          </div>
        </div>

        <div class="cm-card">
          <div class="cm-switch-row">
            <span class="cm-switch-label">频道密码</span>
            <button
              type="button"
              role="switch"
              aria-checked={p.hasPassword}
              aria-label="频道密码"
              class={`st-switch ${p.hasPassword ? "on" : ""}`}
              data-cm-field="has-password"
              disabled={p.saving}
              onClick={p.onToggleHasPassword}
            >
              <span class="st-switch-knob" />
            </button>
          </div>
          <Show when={p.hasPassword}>
            <div class="pw-wrap cm-pw-gap">
              <input
                class="dialog-input"
                type={showPw() ? "text" : "password"}
                inputMode="numeric"
                maxLength={OOPZ_PASSWORD_MAX}
                placeholder="1 至 15 位数字"
                value={p.password}
                disabled={p.saving}
                data-cm-field="password"
                onInput={(e) =>
                  p.onPassword(e.currentTarget.value.replace(/\D/g, "").slice(0, OOPZ_PASSWORD_MAX))
                }
              />
              <button
                type="button"
                class="pw-toggle"
                aria-label={showPw() ? "隐藏密码" : "显示密码"}
                onClick={() => setShowPw((v) => !v)}
              >
                {showPw() ? <EyeOff size={16} /> : <Eye size={16} />}
              </button>
            </div>
          </Show>
        </div>
      </Show>
    </>
  );
}
