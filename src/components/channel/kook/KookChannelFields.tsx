import { For, Show } from "solid-js";
import Check from "lucide-solid/icons/check";
import ChevronDown from "lucide-solid/icons/chevron-down";
import Eye from "lucide-solid/icons/eye";
import EyeOff from "lucide-solid/icons/eye-off";
import type { Role } from "../../../lib/perms";
import {
  KOOK_PASSWORD_MAX,
  KOOK_POST_LAYOUT_OPTIONS,
  KOOK_POST_SORT_OPTIONS,
  KOOK_SLOW_MODE_OPTIONS,
  KOOK_TOPIC_MAX,
  KOOK_VOICE_LIMIT_MAX,
  KOOK_VOICE_QUALITY_OPTIONS,
  kookRoleColorHex,
} from "./kookChannelMeta";

export type KookFormKind = "text" | "voice" | "article" | "category";

export default function KookChannelFields(p: {
  titleId: string;
  isCreate: boolean;
  kind: KookFormKind;
  saving: boolean;
  topic: string;
  onTopic: (v: string) => void;
  slowMode: number;
  onSlowMode: (v: number) => void;
  slowModeReply: number;
  onSlowModeReply: (v: number) => void;
  defaultLayout: number;
  onDefaultLayout: (v: number) => void;
  sortOrder: number;
  onSortOrder: (v: number) => void;
  limitAmount: number;
  onLimitAmount: (v: number) => void;
  voiceQuality: string;
  onVoiceQuality: (v: string) => void;
  password: string;
  onPassword: (v: string) => void;
  showPw: boolean;
  onToggleShowPw: () => void;
  hasPassword: boolean;
  clearPassword: boolean;
  onToggleClearPassword: () => void;
  canSetPrivate: boolean;
  isPrivate: boolean;
  onTogglePrivate: () => void;
  customRoles: Role[];
  privateRoles: number[];
  onToggleRole: (roleId: number) => void;
}) {
  const isCategory = () => p.kind === "category";
  return (
    <>
      <Show when={(p.kind === "text" && !p.isCreate) || p.kind === "article"}>
        <div class="cm-field">
          <div class="folder-field-head">
            <label class="field-label" for={`${p.titleId}-topic`}>频道简介</label>
            <span class="folder-count">{[...p.topic].length}/{KOOK_TOPIC_MAX}</span>
          </div>
          <textarea
            id={`${p.titleId}-topic`}
            class="cm-textarea"
            rows={3}
            maxLength={KOOK_TOPIC_MAX}
            value={p.topic}
            disabled={p.saving}
            data-cm-field="topic"
            onInput={(e) => p.onTopic(e.currentTarget.value)}
          />
        </div>
      </Show>

      <Show when={!p.isCreate && !isCategory()}>
        <div class="cm-field">
          <label class="field-label" for={`${p.titleId}-slow`}>
            {p.kind === "article" ? "发帖慢速模式" : "慢速模式"}
          </label>
          <div class="cm-select">
            <select
              id={`${p.titleId}-slow`}
              value={String(p.slowMode)}
              disabled={p.saving}
              data-cm-field="slow-mode"
              onChange={(e) => p.onSlowMode(Number(e.currentTarget.value))}
            >
              <For each={KOOK_SLOW_MODE_OPTIONS}>
                {(opt) => <option value={String(opt.value)}>{opt.label}</option>}
              </For>
            </select>
            <ChevronDown size={16} class="cm-select-arrow" />
          </div>
        </div>
      </Show>

      <Show when={!p.isCreate && p.kind === "article"}>
        <div class="cm-field">
          <label class="field-label" for={`${p.titleId}-slow-reply`}>回复慢速模式</label>
          <div class="cm-select">
            <select
              id={`${p.titleId}-slow-reply`}
              value={String(p.slowModeReply)}
              disabled={p.saving}
              data-cm-field="slow-mode-reply"
              onChange={(e) => p.onSlowModeReply(Number(e.currentTarget.value))}
            >
              <For each={KOOK_SLOW_MODE_OPTIONS}>
                {(opt) => <option value={String(opt.value)}>{opt.label}</option>}
              </For>
            </select>
            <ChevronDown size={16} class="cm-select-arrow" />
          </div>
        </div>
      </Show>

      <Show when={p.kind === "article"}>
        <div class="cm-row-2">
          <div class="cm-field">
            <label class="field-label" for={`${p.titleId}-layout`}>默认视图</label>
            <div class="cm-select">
              <select
                id={`${p.titleId}-layout`}
                value={String(p.defaultLayout)}
                disabled={p.saving}
                data-cm-field="default-layout"
                onChange={(e) => p.onDefaultLayout(Number(e.currentTarget.value))}
              >
                <For each={KOOK_POST_LAYOUT_OPTIONS}>
                  {(opt) => <option value={String(opt.value)}>{opt.label}</option>}
                </For>
              </select>
              <ChevronDown size={16} class="cm-select-arrow" />
            </div>
          </div>
          <div class="cm-field">
            <label class="field-label" for={`${p.titleId}-sort`}>默认排序</label>
            <div class="cm-select">
              <select
                id={`${p.titleId}-sort`}
                value={String(p.sortOrder)}
                disabled={p.saving}
                data-cm-field="sort-order"
                onChange={(e) => p.onSortOrder(Number(e.currentTarget.value))}
              >
                <For each={KOOK_POST_SORT_OPTIONS}>
                  {(opt) => <option value={String(opt.value)}>{opt.label}</option>}
                </For>
              </select>
              <ChevronDown size={16} class="cm-select-arrow" />
            </div>
          </div>
        </div>
      </Show>

      <Show when={p.kind === "voice"}>
        <div class="cm-row-2">
          <div class="cm-field">
            <div class="folder-field-head">
              <label class="field-label" for={`${p.titleId}-limit`}>人数上限</label>
              <span class="folder-count">0 为不限</span>
            </div>
            <input
              id={`${p.titleId}-limit`}
              class="dialog-input"
              type="number"
              min={0}
              max={KOOK_VOICE_LIMIT_MAX}
              value={String(p.limitAmount)}
              disabled={p.saving}
              data-cm-field="limit"
              onInput={(e) => {
                const n = Number(e.currentTarget.value);
                p.onLimitAmount(Number.isFinite(n) ? Math.trunc(n) : 0);
              }}
            />
          </div>
          <div class="cm-field">
            <label class="field-label" for={`${p.titleId}-quality`}>音质</label>
            <div class="cm-select">
              <select
                id={`${p.titleId}-quality`}
                value={p.voiceQuality}
                disabled={p.saving}
                data-cm-field="voice-quality"
                onChange={(e) => p.onVoiceQuality(e.currentTarget.value)}
              >
                <For each={KOOK_VOICE_QUALITY_OPTIONS}>
                  {(opt) => <option value={opt.value}>{opt.label}</option>}
                </For>
              </select>
              <ChevronDown size={16} class="cm-select-arrow" />
            </div>
          </div>
        </div>

        <div class="cm-field">
          <div class="folder-field-head">
            <label class="field-label" for={`${p.titleId}-pw`}>频道密码</label>
            <Show when={!p.isCreate && p.hasPassword}>
              <button
                type="button"
                class="link-btn"
                data-cm-action="clear-password"
                disabled={p.saving}
                onClick={p.onToggleClearPassword}
              >
                {p.clearPassword ? "取消清空密码" : "清空密码"}
              </button>
            </Show>
          </div>
          <Show
            when={!p.clearPassword}
            fallback={<p class="cm-hint">保存后将移除频道密码</p>}
          >
            <div class="pw-wrap">
              <input
                id={`${p.titleId}-pw`}
                class="dialog-input"
                type={p.showPw ? "text" : "password"}
                maxLength={KOOK_PASSWORD_MAX}
                value={p.password}
                placeholder={!p.isCreate && p.hasPassword ? "已设置密码" : ""}
                disabled={p.saving}
                data-cm-field="password"
                onInput={(e) => p.onPassword(e.currentTarget.value)}
              />
              <button
                type="button"
                class="pw-toggle"
                aria-label={p.showPw ? "隐藏密码" : "显示密码"}
                onClick={p.onToggleShowPw}
              >
                {p.showPw ? <EyeOff size={16} /> : <Eye size={16} />}
              </button>
            </div>
          </Show>
        </div>
      </Show>

      <Show when={p.canSetPrivate}>
        <div class="cm-card">
          <div class="cm-switch-row">
            <span class="cm-switch-label">私密频道</span>
            <button
              type="button"
              role="switch"
              aria-checked={p.isPrivate}
              aria-label="私密频道"
              class={`st-switch ${p.isPrivate ? "on" : ""}`}
              data-cm-field="private"
              disabled={p.saving}
              onClick={p.onTogglePrivate}
            >
              <span class="st-switch-knob" />
            </button>
          </div>
          <Show when={p.isPrivate}>
            <div class="cm-role-list">
              <For each={p.customRoles} fallback={<p class="cm-hint">暂无可授权角色</p>}>
                {(r) => {
                  const checked = () => p.privateRoles.includes(r.id);
                  return (
                    <button
                      type="button"
                      class="cm-role-check"
                      role="checkbox"
                      aria-checked={checked()}
                      disabled={p.saving}
                      data-role-id={r.id}
                      onClick={() => p.onToggleRole(r.id)}
                    >
                      <span class={`check-box ${checked() ? "on" : ""}`}>
                        <Show when={checked()}>
                          <Check size={12} stroke-width={3} />
                        </Show>
                      </span>
                      <span
                        class="cm-role-dot"
                        style={{ background: kookRoleColorHex(r.color) ?? "var(--c-text-3)" }}
                      />
                      <span class="cm-role-name">{r.name}</span>
                    </button>
                  );
                }}
              </For>
            </div>
          </Show>
        </div>
      </Show>
    </>
  );
}
