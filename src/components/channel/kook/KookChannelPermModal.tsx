import { Show, createMemo, createSignal, createUniqueId, onMount } from "solid-js";
import RefreshCw from "lucide-solid/icons/refresh-cw";
import {
  api,
  errorText,
  type KookChannelPerms,
  type KookMemberCandidate,
  type KookUserOverwriteItem,
} from "../../../lib/api";
import {
  ALL,
  channelPerms,
  kookChannelPermGroupsFor,
  type KookChannelPermKind,
  type KookPermTarget,
  type Overwrite,
  type UserOverwrite,
} from "../../../lib/perms";
import { categoryById, channelById, reloadChannels, session } from "../../../stores/session";
import Modal from "../../common/Modal";
import KookPermMatrix from "./KookPermMatrix";
import KookPermTargetList from "./KookPermTargetList";
import {
  checkKookRemoveSelfLock,
  checkKookSyncSelfLock,
  kookTargetKey,
  orderKookPermDrafts,
  setPermTriState,
  validateKookPermChange,
  type PermTriState,
} from "./kookChannelMeta";

type DraftMap = Record<string, { target: KookPermTarget; allow: number; deny: number }>;

export default function KookChannelPermModal(p: {
  guildId: string;
  channelId: string;
  channelName: string;
  kind: KookChannelPermKind;
  hasParent: boolean;
  onClose: () => void;
}) {
  const titleId = createUniqueId();
  const [loading, setLoading] = createSignal(true);
  const [loadError, setLoadError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  const [permSync, setPermSync] = createSignal(false);
  const [overwrites, setOverwrites] = createSignal<Overwrite[]>([]);
  const [userOverwrites, setUserOverwrites] = createSignal<KookUserOverwriteItem[]>([]);
  const [selected, setSelected] = createSignal<KookPermTarget>({ roleId: 0 });
  const [drafts, setDrafts] = createSignal<DraftMap>({});
  const [adding, setAdding] = createSignal(false);

  const access = createMemo(() => session.access[p.guildId]?.data);
  const meId = createMemo(() => session.me?.id ?? "");

  const applyServerPerms = (data: KookChannelPerms) => {
    const hasEveryone = data.overwrites.some((o) => o.roleId === 0);
    const list = hasEveryone
      ? data.overwrites
      : [{ roleId: 0, allow: 0, deny: 0 }, ...data.overwrites];
    setPermSync(data.permissionSync);
    setOverwrites(list);
    setUserOverwrites(data.userOverwrites);
    setDrafts({});
    const cur = selected();
    const exists =
      "roleId" in cur
        ? list.some((o) => o.roleId === cur.roleId)
        : data.userOverwrites.some((u) => u.userId === cur.userId);
    if (!exists) setSelected({ roleId: 0 });
  };

  const fetchPerms = async () => {
    setLoading(true);
    setLoadError(null);
    try {
      applyServerPerms(await api.kookChannelPermsGet(p.channelId));
    } catch (e) {
      setLoadError(errorText(e));
    } finally {
      setLoading(false);
    }
  };

  onMount(() => {
    void fetchPerms();
  });

  const serverBitsOf = (target: KookPermTarget): { allow: number; deny: number } => {
    if ("roleId" in target) {
      const hit = overwrites().find((o) => o.roleId === target.roleId);
      return { allow: hit?.allow ?? 0, deny: hit?.deny ?? 0 };
    }
    const hit = userOverwrites().find((u) => u.userId === target.userId);
    return { allow: hit?.allow ?? 0, deny: hit?.deny ?? 0 };
  };

  const activeBits = createMemo(() => {
    const cur = selected();
    const draft = drafts()[kookTargetKey(cur)];
    return draft ? { allow: draft.allow, deny: draft.deny } : serverBitsOf(cur);
  });

  const mergedOverwrites = createMemo((): { ow: Overwrite[]; uow: UserOverwrite[] } => {
    const d = drafts();
    const ow = overwrites().map((o) => {
      const hit = d[kookTargetKey({ roleId: o.roleId })];
      return hit ? { roleId: o.roleId, allow: hit.allow, deny: hit.deny } : o;
    });
    const uow = userOverwrites().map((u) => {
      const hit = d[kookTargetKey({ userId: u.userId })];
      return { userId: u.userId, allow: hit ? hit.allow : u.allow, deny: hit ? hit.deny : u.deny };
    });
    return { ow, uow };
  });

  const baseUserOverwrites = (): UserOverwrite[] =>
    userOverwrites().map((u) => ({ userId: u.userId, allow: u.allow, deny: u.deny }));

  const callerEffectivePerms = createMemo(() => {
    const a = access();
    const id = meId();
    if (!a || !id) return ALL;
    return channelPerms(a, id, overwrites(), baseUserOverwrites());
  });

  const permGroups = createMemo(() => kookChannelPermGroupsFor(p.kind));
  const hasDirty = () => Object.keys(drafts()).length > 0;

  const updateBit = (bit: number, next: PermTriState) => {
    if (busy()) return;
    setError(null);
    const curTarget = selected();
    const cur = activeBits();
    const nextBits = setPermTriState(cur.allow, cur.deny, bit, next);
    const merged = mergedOverwrites();
    const selfLockErr = validateKookPermChange(
      access(),
      meId(),
      merged.ow,
      merged.uow,
      curTarget,
      nextBits.allow,
      nextBits.deny,
    );
    if (selfLockErr) return void setError(selfLockErr);
    const key = kookTargetKey(curTarget);
    const base = serverBitsOf(curTarget);
    setDrafts((prev) => {
      const copy = { ...prev };
      if (nextBits.allow === base.allow && nextBits.deny === base.deny) delete copy[key];
      else copy[key] = { target: curTarget, allow: nextBits.allow, deny: nextBits.deny };
      return copy;
    });
  };

  const addRole = async (roleId: number) => {
    if (busy()) return;
    setBusy(true);
    setError(null);
    try {
      await api.kookChannelRoleCreate(p.channelId, { roleId }, p.guildId);
      setOverwrites((prev) =>
        prev.some((o) => o.roleId === roleId) ? prev : [...prev, { roleId, allow: 0, deny: 0 }],
      );
      setPermSync(false);
      setSelected({ roleId });
      setAdding(false);
      void reloadChannels(p.guildId);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const addUser = async (member: KookMemberCandidate) => {
    if (busy()) return;
    setBusy(true);
    setError(null);
    try {
      await api.kookChannelRoleCreate(p.channelId, { userId: member.id }, p.guildId);
      setUserOverwrites((prev) =>
        prev.some((u) => u.userId === member.id)
          ? prev
          : [
              ...prev,
              {
                userId: member.id,
                username: member.username,
                nickname: member.nickname,
                identifyNum: member.identifyNum,
                avatar: member.avatar,
                allow: 0,
                deny: 0,
              },
            ],
      );
      setPermSync(false);
      setSelected({ userId: member.id });
      setAdding(false);
      void reloadChannels(p.guildId);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const removeTarget = async (target: KookPermTarget) => {
    if (busy() || ("roleId" in target && target.roleId === 0)) return;
    if (checkKookRemoveSelfLock(access(), meId(), overwrites(), baseUserOverwrites(), target)) {
      setError("不可移除自身权限管理");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await api.kookChannelRoleDelete(p.channelId, target, p.guildId);
      const key = kookTargetKey(target);
      setDrafts((prev) => {
        const copy = { ...prev };
        delete copy[key];
        return copy;
      });
      if ("roleId" in target) setOverwrites((prev) => prev.filter((o) => o.roleId !== target.roleId));
      else setUserOverwrites((prev) => prev.filter((u) => u.userId !== target.userId));
      if (kookTargetKey(selected()) === key) setSelected({ roleId: 0 });
      setPermSync(false);
      await reloadChannels(p.guildId);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const syncWithParent = async () => {
    if (busy() || !p.hasParent) return;
    const parentId = channelById(p.channelId)?.channel.parentId;
    const parent = parentId && parentId !== "0" ? categoryById(parentId)?.group : undefined;
    if (
      parent &&
      checkKookSyncSelfLock(access(), meId(), parent.overwrites ?? [], parent.userOverwrites ?? [])
    ) {
      setError("同步分组权限将移除自身权限管理");
      return;
    }
    setBusy(true);
    setError(null);
    try {
      applyServerPerms(await api.kookChannelRoleSync(p.channelId, p.guildId));
      await reloadChannels(p.guildId);
    } catch (e) {
      setError(errorText(e));
    } finally {
      setBusy(false);
    }
  };

  const saveAll = async () => {
    if (busy() || !hasDirty()) return;
    const entries = Object.entries(drafts()).map(([key, item]) => ({ key, ...item }));
    const ordered = orderKookPermDrafts(
      access(),
      meId(),
      overwrites(),
      baseUserOverwrites(),
      entries,
    );
    if (!ordered) {
      setError("不可移除自身权限管理");
      return;
    }
    setBusy(true);
    setError(null);
    let savedAny = false;
    try {
      for (const item of ordered) {
        const updated = await api.kookChannelRoleUpdate(
          p.channelId,
          item.target,
          item.allow,
          item.deny,
          p.guildId,
        );
        savedAny = true;
        setPermSync(false);
        if ("roleId" in item.target) {
          const rid = item.target.roleId;
          setOverwrites((prev) =>
            prev.map((o) => (o.roleId === rid ? { ...o, allow: updated.allow, deny: updated.deny } : o)),
          );
        } else {
          const uid = item.target.userId;
          setUserOverwrites((prev) =>
            prev.map((u) => (u.userId === uid ? { ...u, allow: updated.allow, deny: updated.deny } : u)),
          );
        }
        setDrafts((prev) => {
          const copy = { ...prev };
          delete copy[item.key];
          return copy;
        });
      }
    } catch (e) {
      setError(errorText(e));
    } finally {
      if (savedAny) await reloadChannels(p.guildId);
      setBusy(false);
    }
  };

  return (
    <Modal onClose={() => !busy() && p.onClose()} labelledby={titleId} dismissOutside={!busy()}>
      <div
        class="dialog cm-dialog cm-perm-dialog"
        data-modal-kind="kook-channel-perms"
        data-channel-id={p.channelId}
      >
        <div class="cm-perm-head">
          <div class="cm-perm-title-row">
            <h3 id={titleId}>{p.kind === "category" ? "分组权限" : "频道权限"}</h3>
            <span class="cm-perm-sub">{p.channelName}</span>
          </div>
          <Show when={p.hasParent && !loading() && !loadError()}>
            <div class="cm-sync-bar">
              <span
                class={`cm-sync-badge ${permSync() ? "synced" : "unsynced"}`}
                data-kook-perm-sync={permSync() ? "1" : "0"}
              >
                {permSync() ? "已同步分组权限" : "未同步分组权限"}
              </span>
              <button
                type="button"
                class="st-btn brand"
                disabled={busy()}
                data-kook-perm-sync-btn="true"
                onClick={() => void syncWithParent()}
              >
                <RefreshCw size={13} />
                <span>同步分组权限</span>
              </button>
            </div>
          </Show>
        </div>

        <Show
          when={!loading() && !loadError()}
          fallback={
            <div class="cm-state-box">
              <Show when={loadError()} fallback={<p class="cm-muted">正在加载权限设置</p>}>
                {(err) => (
                  <>
                    <p class="dialog-error" role="alert">{err()}</p>
                    <button type="button" class="st-btn brand" onClick={() => void fetchPerms()}>
                      重试
                    </button>
                  </>
                )}
              </Show>
            </div>
          }
        >
          <div class="cm-perm-body">
            <KookPermTargetList
              guildId={p.guildId}
              roles={access()?.roles ?? []}
              overwrites={overwrites()}
              userOverwrites={userOverwrites()}
              selectedKey={kookTargetKey(selected())}
              isDirty={(k) => Boolean(drafts()[k])}
              adding={adding()}
              busy={busy()}
              onToggleAdding={() => setAdding((v) => !v)}
              onCloseAdding={() => setAdding(false)}
              onSelect={(target) => {
                setError(null);
                setSelected(target);
              }}
              onRemove={(target) => void removeTarget(target)}
              onAddRole={(rid) => void addRole(rid)}
              onAddUser={(m) => void addUser(m)}
            />

            <KookPermMatrix
              groups={permGroups()}
              allow={activeBits().allow}
              deny={activeBits().deny}
              callerPerms={callerEffectivePerms()}
              busy={busy()}
              onChange={updateBit}
            />
          </div>
        </Show>

        <Show when={error()}>{(m) => <p class="dialog-error" role="alert">{m()}</p>}</Show>

        <div class="dialog-actions cm-actions">
          <Show when={hasDirty()}>
            <button
              type="button"
              class="dialog-cancel"
              disabled={busy()}
              onClick={() => {
                setDrafts({});
                setError(null);
              }}
            >
              重置
            </button>
          </Show>
          <button type="button" class="dialog-cancel" disabled={busy()} onClick={p.onClose}>
            关闭
          </button>
          <button
            type="button"
            class="dialog-primary"
            data-kook-perm-save="true"
            disabled={busy() || loading() || Boolean(loadError()) || !hasDirty()}
            onClick={() => void saveAll()}
          >
            保存
          </button>
        </div>
      </div>
    </Modal>
  );
}
