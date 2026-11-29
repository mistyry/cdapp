import { For, Show } from "solid-js";
import Check from "lucide-solid/icons/check";
import Lock from "lucide-solid/icons/lock";
import type { OopzMemberItem } from "../../../lib/api";
import type { Role } from "../../../lib/perms";
import OopzMemberPicker from "./OopzMemberPicker";
import { oopzSortedRoles } from "./oopzChannelMeta";

function RoleChecklist(p: {
  roles: Role[];
  selected: number[];
  ownerRoleId: number | null;
  disabled: boolean;
  groupKey: string;
  onToggle: (roleId: number) => void;
}) {
  return (
    <div class="cm-role-list" data-oopz-role-group={p.groupKey}>
      <For each={p.roles} fallback={<p class="cm-hint">暂无身份组</p>}>
        {(r) => {
          const isOwner = () =>
            r.kind === "owner" || (p.ownerRoleId !== null && r.id === p.ownerRoleId);
          const checked = () => isOwner() || p.selected.includes(r.id);
          return (
            <button
              type="button"
              class="cm-role-check"
              role="checkbox"
              aria-checked={checked()}
              disabled={p.disabled || isOwner()}
              data-role-id={r.id}
              data-role-owner={isOwner() ? "1" : undefined}
              onClick={() => p.onToggle(r.id)}
            >
              <span class={`check-box ${checked() ? "on" : ""}`}>
                <Show when={checked()}>
                  <Check size={12} stroke-width={3} />
                </Show>
              </span>
              <span class="cm-role-name">{r.name}</span>
              <Show when={isOwner()}>
                <span class="cm-owner-lock" aria-label="默认允许">
                  <Lock size={12} />
                </span>
              </Show>
            </button>
          );
        }}
      </For>
    </div>
  );
}

export default function OopzSettingPermsTab(p: {
  area: string;
  channelType: "TEXT" | "VOICE" | "ARTICLE";
  isHome: boolean;
  hasPassword: boolean;
  saving: boolean;
  allRoles: Role[];
  ownerRoleId: number | null;
  accessEnabled: boolean;
  onToggleAccess: () => void;
  accessibleRoles: number[];
  onToggleAccessibleRole: (roleId: number) => void;
  accessibleMembers: OopzMemberItem[];
  lockedMemberUid?: string;
  onAddMember: (member: OopzMemberItem) => void;
  onRemoveMember: (uid: string) => void;
  textControlEnabled: boolean;
  onToggleTextControl: () => void;
  textRoles: number[];
  onToggleTextRole: (roleId: number) => void;
  voiceControlEnabled: boolean;
  onToggleVoiceControl: () => void;
  voiceRoles: number[];
  onToggleVoiceRole: (roleId: number) => void;
  articleControlEnabled: boolean;
  onToggleArticleControl: () => void;
  articleRoles: number[];
  onToggleArticleRole: (roleId: number) => void;
}) {
  return (
    <>
      <Show when={!p.isHome}>
        <div class="cm-card">
          <div class="cm-switch-row">
            <span class="cm-switch-label">私密频道访问控制</span>
            <button
              type="button"
              role="switch"
              aria-checked={p.accessEnabled}
              aria-label="私密频道访问控制"
              class={`st-switch ${p.accessEnabled ? "on" : ""}`}
              data-cm-field="access-control"
              disabled={p.saving}
              onClick={p.onToggleAccess}
            >
              <span class="st-switch-knob" />
            </button>
          </div>
          <Show when={p.channelType === "VOICE" && p.hasPassword && p.accessEnabled}>
            <p class="cm-notice" role="status">知晓密码即可进入频道</p>
          </Show>
          <Show when={p.accessEnabled}>
            <div class="cm-perm-section">
              <div class="field-label">授权身份组</div>
              <RoleChecklist
                roles={oopzSortedRoles(p.allRoles, false, p.accessibleRoles)}
                selected={p.accessibleRoles}
                ownerRoleId={p.ownerRoleId}
                disabled={p.saving}
                groupKey="accessible"
                onToggle={p.onToggleAccessibleRole}
              />
            </div>
            <OopzMemberPicker
              area={p.area}
              members={p.accessibleMembers}
              disabled={p.saving}
              lockedUid={p.lockedMemberUid}
              onAdd={p.onAddMember}
              onRemove={p.onRemoveMember}
            />
          </Show>
        </div>
      </Show>

      <Show when={p.channelType === "TEXT" || p.channelType === "VOICE"}>
        <div class="cm-card">
          <div class="cm-switch-row">
            <span class="cm-switch-label">文字发言权限</span>
            <button
              type="button"
              role="switch"
              aria-checked={p.textControlEnabled}
              aria-label="文字发言权限"
              class={`st-switch ${p.textControlEnabled ? "on" : ""}`}
              data-cm-field="text-control"
              disabled={p.saving}
              onClick={p.onToggleTextControl}
            >
              <span class="st-switch-knob" />
            </button>
          </div>
          <Show when={p.textControlEnabled}>
            <RoleChecklist
              roles={oopzSortedRoles(p.allRoles, true, p.textRoles)}
              selected={p.textRoles}
              ownerRoleId={p.ownerRoleId}
              disabled={p.saving}
              groupKey="text"
              onToggle={p.onToggleTextRole}
            />
          </Show>
        </div>
      </Show>

      <Show when={p.channelType === "VOICE"}>
        <div class="cm-card">
          <div class="cm-switch-row">
            <span class="cm-switch-label">语音说话权限</span>
            <button
              type="button"
              role="switch"
              aria-checked={p.voiceControlEnabled}
              aria-label="语音说话权限"
              class={`st-switch ${p.voiceControlEnabled ? "on" : ""}`}
              data-cm-field="voice-control"
              disabled={p.saving}
              onClick={p.onToggleVoiceControl}
            >
              <span class="st-switch-knob" />
            </button>
          </div>
          <Show when={p.voiceControlEnabled}>
            <RoleChecklist
              roles={oopzSortedRoles(p.allRoles, true, p.voiceRoles)}
              selected={p.voiceRoles}
              ownerRoleId={p.ownerRoleId}
              disabled={p.saving}
              groupKey="voice"
              onToggle={p.onToggleVoiceRole}
            />
          </Show>
        </div>
      </Show>

      <Show when={p.channelType === "ARTICLE"}>
        <div class="cm-card">
          <div class="cm-switch-row">
            <span class="cm-switch-label">帖子发布权限</span>
            <button
              type="button"
              role="switch"
              aria-checked={p.articleControlEnabled}
              aria-label="帖子发布权限"
              class={`st-switch ${p.articleControlEnabled ? "on" : ""}`}
              data-cm-field="article-control"
              disabled={p.saving}
              onClick={p.onToggleArticleControl}
            >
              <span class="st-switch-knob" />
            </button>
          </div>
          <Show when={p.articleControlEnabled}>
            <RoleChecklist
              roles={oopzSortedRoles(p.allRoles, true, p.articleRoles)}
              selected={p.articleRoles}
              ownerRoleId={p.ownerRoleId}
              disabled={p.saving}
              groupKey="article"
              onToggle={p.onToggleArticleRole}
            />
          </Show>
        </div>
      </Show>
    </>
  );
}
