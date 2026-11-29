import { For, Show, createMemo } from "solid-js";
import Plus from "lucide-solid/icons/plus";
import Trash from "lucide-solid/icons/trash";
import type { KookMemberCandidate, KookUserOverwriteItem } from "../../../lib/api";
import type { KookPermTarget, Overwrite, Role } from "../../../lib/perms";
import Avatar from "../../common/Avatar";
import KookPermAddPanel from "./KookPermAddPanel";
import { kookRoleColorHex, kookTargetKey } from "./kookChannelMeta";

export default function KookPermTargetList(p: {
  guildId: string;
  roles: Role[];
  overwrites: Overwrite[];
  userOverwrites: KookUserOverwriteItem[];
  selectedKey: string;
  isDirty: (key: string) => boolean;
  adding: boolean;
  busy: boolean;
  onToggleAdding: () => void;
  onCloseAdding: () => void;
  onSelect: (target: KookPermTarget) => void;
  onRemove: (target: KookPermTarget) => void;
  onAddRole: (roleId: number) => void;
  onAddUser: (member: KookMemberCandidate) => void;
}) {
  const roleMap = createMemo(() => {
    const map = new Map<number, { name: string; color: number; position: number }>();
    for (const r of p.roles) map.set(r.id, { name: r.name, color: r.color, position: r.position });
    return map;
  });

  const orderedRoleOverwrites = createMemo(() => {
    const map = roleMap();
    return p.overwrites
      .slice()
      .sort((a, b) => {
        if (a.roleId === 0) return -1;
        if (b.roleId === 0) return 1;
        return (map.get(a.roleId)?.position ?? 0) - (map.get(b.roleId)?.position ?? 0) || a.roleId - b.roleId;
      });
  });

  const availableRoles = createMemo(() => {
    const existing = new Set(p.overwrites.map((o) => o.roleId));
    return p.roles
      .filter((r) => r.id !== 0 && r.kind !== "everyone" && !existing.has(r.id))
      .slice()
      .sort((a, b) => a.position - b.position || a.id - b.id);
  });

  const existingUserIds = createMemo(() => new Set(p.userOverwrites.map((u) => u.userId)));

  return (
    <div class="cm-perm-sidebar">
      <div class="cm-perm-side-head">
        <span>权限对象</span>
        <button
          type="button"
          class="icon-btn"
          data-tip="添加对象"
          aria-label="添加对象"
          aria-expanded={p.adding}
          data-kook-perm-add="true"
          disabled={p.busy}
          onClick={p.onToggleAdding}
        >
          <Plus size={16} />
        </button>
      </div>

      <Show when={p.adding}>
        <KookPermAddPanel
          guildId={p.guildId}
          availableRoles={availableRoles()}
          existingUserIds={existingUserIds()}
          busy={p.busy}
          onAddRole={p.onAddRole}
          onAddUser={p.onAddUser}
          onClose={p.onCloseAdding}
        />
      </Show>

      <div class="cm-target-list" role="listbox" aria-label="权限对象列表">
        <For each={orderedRoleOverwrites()}>
          {(ow) => {
            const target: KookPermTarget = { roleId: ow.roleId };
            const key = kookTargetKey(target);
            const roleInfo = () => roleMap().get(ow.roleId);
            const name = () =>
              ow.roleId === 0 ? "@全体成员" : roleInfo()?.name || `角色 ${ow.roleId}`;
            const selected = () => p.selectedKey === key;
            const dirty = () => p.isDirty(key);
            return (
              <div class={`cm-target-item ${selected() ? "active" : ""}`} data-perm-target={key}>
                <button
                  type="button"
                  class="cm-target-btn"
                  role="option"
                  aria-selected={selected()}
                  onClick={() => p.onSelect(target)}
                >
                  <span
                    class="cm-role-dot"
                    style={{
                      background:
                        ow.roleId === 0
                          ? "var(--c-text-3)"
                          : kookRoleColorHex(roleInfo()?.color ?? 0) ?? "var(--c-brand)",
                    }}
                  />
                  <span class="cm-target-name">{name()}</span>
                  <Show when={dirty()}>
                    <span class="cm-dirty-dot" aria-label="有未保存更改" />
                  </Show>
                </button>
                <Show when={ow.roleId !== 0}>
                  <button
                    type="button"
                    class="cm-target-del"
                    aria-label={`移除 ${name()}`}
                    data-tip="移除对象"
                    disabled={p.busy}
                    data-perm-remove={key}
                    onClick={() => p.onRemove(target)}
                  >
                    <Trash size={13} />
                  </button>
                </Show>
              </div>
            );
          }}
        </For>

        <For each={p.userOverwrites}>
          {(u) => {
            const target: KookPermTarget = { userId: u.userId };
            const key = kookTargetKey(target);
            const display = () => u.nickname || u.username || u.userId;
            const selected = () => p.selectedKey === key;
            const dirty = () => p.isDirty(key);
            return (
              <div class={`cm-target-item ${selected() ? "active" : ""}`} data-perm-target={key}>
                <button
                  type="button"
                  class="cm-target-btn"
                  role="option"
                  aria-selected={selected()}
                  onClick={() => p.onSelect(target)}
                >
                  <Avatar
                    user={{
                      id: u.userId,
                      name: display(),
                      avatar: u.avatar || undefined,
                      online: true,
                    }}
                    size={20}
                  />
                  <span class="cm-target-name">{display()}</span>
                  <Show when={u.identifyNum}>
                    <span class="cm-add-tag">#{u.identifyNum}</span>
                  </Show>
                  <Show when={dirty()}>
                    <span class="cm-dirty-dot" aria-label="有未保存更改" />
                  </Show>
                </button>
                <button
                  type="button"
                  class="cm-target-del"
                  aria-label={`移除 ${display()}`}
                  data-tip="移除对象"
                  disabled={p.busy}
                  data-perm-remove={key}
                  onClick={() => p.onRemove(target)}
                >
                  <Trash size={13} />
                </button>
              </div>
            );
          }}
        </For>
      </div>
    </div>
  );
}
