import { For, Show, createEffect, createSignal, onCleanup } from "solid-js";
import Plus from "lucide-solid/icons/plus";
import Search from "lucide-solid/icons/search";
import X from "lucide-solid/icons/x";
import { api, errorText, type OopzMemberItem } from "../../../lib/api";
import Avatar from "../../common/Avatar";

export default function OopzMemberPicker(p: {
  area: string;
  members: OopzMemberItem[];
  disabled: boolean;
  lockedUid?: string;
  onAdd: (member: OopzMemberItem) => void;
  onRemove: (uid: string) => void;
}) {
  const [keyword, setKeyword] = createSignal("");
  const [results, setResults] = createSignal<OopzMemberItem[]>([]);
  const [searching, setSearching] = createSignal(false);
  const [searchError, setSearchError] = createSignal<string | null>(null);

  let timer: ReturnType<typeof setTimeout> | undefined;
  let seq = 0;

  createEffect(() => {
    const q = keyword().trim();
    clearTimeout(timer);
    if (!q) {
      seq++;
      setResults([]);
      setSearching(false);
      setSearchError(null);
      return;
    }
    const my = ++seq;
    setSearching(true);
    setSearchError(null);
    timer = setTimeout(() => {
      void api.oopzPrivateMemberSearch(p.area, q, 1).then(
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

  const displayOf = (m: OopzMemberItem) => m.nickname || m.name || m.uid;
  const hasUid = (uid: string) => p.members.some((m) => m.uid === uid);

  return (
    <div class="cm-member-picker">
      <div class="field-label">授权成员</div>
      <div class="cm-member-chips">
        <For each={p.members} fallback={<p class="cm-hint">暂无授权成员</p>}>
          {(m) => {
            const locked = () => Boolean(p.lockedUid && m.uid === p.lockedUid);
            return (
              <div class="cm-member-chip" data-oopz-member-uid={m.uid}>
                <Avatar
                  user={{
                    id: m.uid,
                    name: displayOf(m),
                    avatar: m.avatar || undefined,
                    online: true,
                  }}
                  size={20}
                />
                <span class="cm-member-chip-name">{displayOf(m)}</span>
                <Show when={m.pid}>
                  <span class="cm-add-tag">{m.pid}</span>
                </Show>
                <button
                  type="button"
                  class="cm-chip-del"
                  aria-label={`移除 ${displayOf(m)}`}
                  disabled={p.disabled || locked()}
                  data-oopz-member-remove={m.uid}
                  data-oopz-member-locked={locked() ? "1" : undefined}
                  onClick={() => !locked() && p.onRemove(m.uid)}
                >
                  <X size={13} />
                </button>
              </div>
            );
          }}
        </For>
      </div>

      <div class="cm-search-box">
        <Search size={14} />
        <input
          type="text"
          value={keyword()}
          placeholder="搜索域成员"
          aria-label="搜索域成员"
          disabled={p.disabled}
          data-oopz-member-search="true"
          onInput={(e) => setKeyword(e.currentTarget.value)}
        />
      </div>

      <Show when={searchError()}>
        {(err) => <p class="dialog-error" role="alert">{err()}</p>}
      </Show>

      <Show when={keyword().trim()}>
        <div class="cm-add-list cm-member-results">
          <Show when={!searching()} fallback={<p class="cm-hint">正在搜索</p>}>
            <For each={results()} fallback={<p class="cm-hint">未找到匹配成员</p>}>
              {(m) => {
                const added = () => hasUid(m.uid);
                return (
                  <button
                    type="button"
                    class="cm-add-row"
                    disabled={p.disabled || added()}
                    data-oopz-member-add={m.uid}
                    onClick={() => p.onAdd(m)}
                  >
                    <Avatar
                      user={{
                        id: m.uid,
                        name: displayOf(m),
                        avatar: m.avatar || undefined,
                        online: true,
                      }}
                      size={22}
                    />
                    <span class="cm-add-name">{displayOf(m)}</span>
                    <Show when={m.pid}>
                      <span class="cm-add-tag">{m.pid}</span>
                    </Show>
                    <Show
                      when={added()}
                      fallback={
                        <span class="cm-add-action">
                          <Plus size={13} />
                        </span>
                      }
                    >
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
