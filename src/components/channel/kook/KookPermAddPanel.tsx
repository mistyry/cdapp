import { For, Show, createEffect, createSignal, onCleanup } from "solid-js";
import Search from "lucide-solid/icons/search";
import X from "lucide-solid/icons/x";
import { api, errorText, type KookMemberCandidate } from "../../../lib/api";
import type { Role } from "../../../lib/perms";
import Avatar from "../../common/Avatar";
import { kookRoleColorHex } from "./kookChannelMeta";

export default function KookPermAddPanel(p: {
  guildId: string;
  availableRoles: Role[];
  existingUserIds: Set<string>;
  busy: boolean;
  onAddRole: (roleId: number) => void;
  onAddUser: (member: KookMemberCandidate) => void;
  onClose: () => void;
}) {
  const [tab, setTab] = createSignal<"role" | "member">("role");
  const [query, setQuery] = createSignal("");
  const [results, setResults] = createSignal<KookMemberCandidate[]>([]);
  const [searching, setSearching] = createSignal(false);
  const [searchError, setSearchError] = createSignal<string | null>(null);

  let timer: ReturnType<typeof setTimeout> | undefined;
  let seq = 0;

  createEffect(() => {
    if (tab() !== "member") {
      clearTimeout(timer);
      seq++;
      setSearching(false);
      return;
    }
    const q = query().trim();
    clearTimeout(timer);
    const my = ++seq;
    setSearching(true);
    setSearchError(null);
    timer = setTimeout(() => {
      void api.kookMemberSearch(p.guildId, q, 1).then(
        (list) => {
          if (my !== seq) return;
          setResults(list);
          setSearching(false);
        },
        (e) => {
          if (my !== seq) return;
          setSearchError(errorText(e));
          setSearching(false);
        },
      );
    }, 250);
  });

  onCleanup(() => {
    clearTimeout(timer);
    seq++;
  });

  return (
    <div class="cm-add-panel" data-kook-perm-add-panel="true">
      <div class="cm-add-head">
        <div class="cm-mini-tabs" role="tablist" aria-label="添加权限对象类型">
          <button
            type="button"
            role="tab"
            aria-selected={tab() === "role"}
            class="cm-mini-tab"
            onClick={() => setTab("role")}
          >
            角色
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab() === "member"}
            class="cm-mini-tab"
            onClick={() => setTab("member")}
          >
            成员
          </button>
        </div>
        <button
          type="button"
          class="icon-btn"
          aria-label="关闭添加面板"
          onClick={p.onClose}
        >
          <X size={15} />
        </button>
      </div>

      <Show when={tab() === "role"}>
        <div class="cm-add-list">
          <For each={p.availableRoles} fallback={<p class="cm-hint">没有可添加的角色</p>}>
            {(r) => (
              <button
                type="button"
                class="cm-add-row"
                disabled={p.busy}
                data-add-role-id={r.id}
                onClick={() => p.onAddRole(r.id)}
              >
                <span
                  class="cm-role-dot"
                  style={{ background: kookRoleColorHex(r.color) ?? "var(--c-text-3)" }}
                />
                <span class="cm-add-name">{r.name}</span>
              </button>
            )}
          </For>
        </div>
      </Show>

      <Show when={tab() === "member"}>
        <div class="cm-search-box">
          <Search size={14} />
          <input
            type="text"
            value={query()}
            placeholder="搜索成员"
            aria-label="搜索成员"
            data-kook-member-search="true"
            onInput={(e) => setQuery(e.currentTarget.value)}
          />
        </div>
        <div class="cm-add-list">
          <Show when={searchError()}>
            {(err) => <p class="dialog-error" role="alert">{err()}</p>}
          </Show>
          <Show when={!searching()} fallback={<p class="cm-hint">正在搜索</p>}>
            <For each={results()} fallback={<p class="cm-hint">未找到匹配成员</p>}>
              {(m) => {
                const added = () => p.existingUserIds.has(m.id);
                const display = () => m.nickname || m.username || m.id;
                return (
                  <button
                    type="button"
                    class="cm-add-row"
                    disabled={p.busy || added()}
                    data-add-user-id={m.id}
                    onClick={() => p.onAddUser(m)}
                  >
                    <Avatar user={{ id: m.id, name: display(), avatar: m.avatar || undefined, online: true }} size={22} />
                    <span class="cm-add-name">{display()}</span>
                    <Show when={m.identifyNum}>
                      <span class="cm-add-tag">#{m.identifyNum}</span>
                    </Show>
                    <Show when={added()}>
                      <span class="cm-added-tag">已添加</span>
                    </Show>
                  </button>
                );
              }}
            </For>
          </Show>
        </div>
      </Show>
    </div>
  );
}
