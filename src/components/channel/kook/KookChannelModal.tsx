import { For, Show, createMemo, createSignal, createUniqueId, onMount } from "solid-js";
import ChevronDown from "lucide-solid/icons/chevron-down";
import Folder from "lucide-solid/icons/folder";
import { api, errorText, type KookChannelDetail, type KookChannelUpdateReq } from "../../../lib/api";
import { ALL, basePerms } from "../../../lib/perms";
import { guildById, guildCapsOf, reloadChannels, session } from "../../../stores/session";
import Modal from "../../common/Modal";
import { ArticleIcon, KookHash, VoiceIcon } from "../../common/icons";
import KookChannelFields, { type KookFormKind } from "./KookChannelFields";
import {
  KOOK_NAME_MAX,
  KOOK_TOPIC_MAX,
  KOOK_VOICE_LIMIT_MAX,
} from "./kookChannelMeta";

export type KookModalMode =
  | {
      mode: "create";
      guildId: string;
      defaultKind: KookFormKind;
      defaultParentId?: string | null;
    }
  | {
      mode: "edit";
      guildId: string;
      channelId: string;
      isCategory: boolean;
      initialName: string;
      initialKind: KookFormKind;
    };

const KIND_OPTIONS: ReadonlyArray<{ value: KookFormKind; label: string }> = [
  { value: "text", label: "文字频道" },
  { value: "voice", label: "语音频道" },
  { value: "article", label: "帖子频道" },
  { value: "category", label: "分组" },
];

function kindTypeNum(kind: KookFormKind): number {
  if (kind === "voice") return 2;
  if (kind === "article") return 4;
  return 1;
}

export default function KookChannelModal(p: {
  spec: KookModalMode;
  onClose: () => void;
}) {
  let nameInput!: HTMLInputElement;
  const titleId = createUniqueId();
  const isCreate = () => p.spec.mode === "create";
  const guildId = () => p.spec.guildId;

  const [kind, setKind] = createSignal<KookFormKind>(
    p.spec.mode === "create" ? p.spec.defaultKind : p.spec.initialKind,
  );
  const [name, setName] = createSignal(p.spec.mode === "edit" ? p.spec.initialName : "");
  const [parentId, setParentId] = createSignal(
    p.spec.mode === "create" ? (p.spec.defaultParentId ?? "") : "",
  );
  const [topic, setTopic] = createSignal("");
  const [slowMode, setSlowMode] = createSignal(0);
  const [slowModeReply, setSlowModeReply] = createSignal(0);
  const [defaultLayout, setDefaultLayout] = createSignal(1);
  const [sortOrder, setSortOrder] = createSignal(1);
  const [limitAmount, setLimitAmount] = createSignal(0);
  const [voiceQuality, setVoiceQuality] = createSignal("2");
  const [password, setPassword] = createSignal("");
  const [showPw, setShowPw] = createSignal(false);
  const [hasPassword, setHasPassword] = createSignal(false);
  const [clearPassword, setClearPassword] = createSignal(false);
  const [isPrivate, setIsPrivate] = createSignal(false);
  const [privateRoles, setPrivateRoles] = createSignal<number[]>([]);

  const [loaded, setLoaded] = createSignal<KookChannelDetail | null>(null);
  const [loading, setLoading] = createSignal(p.spec.mode === "edit");
  const [loadError, setLoadError] = createSignal<string | null>(null);
  const [saving, setSaving] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  const categories = createMemo(() =>
    (guildById(guildId())?.groups ?? []).filter((g) => !g.loose),
  );
  const customRoles = createMemo(() => {
    const roles = session.access[guildId()]?.data?.roles ?? [];
    return roles
      .filter((r) => r.id !== 0 && r.kind !== "everyone")
      .slice()
      .sort((a, b) => a.position - b.position || a.id - b.id);
  });
  const isCategory = () => kind() === "category";
  const canSetPrivate = createMemo(
    () => isCreate() && !isCategory() && Boolean(guildCapsOf(guildId())?.manageRoles),
  );

  const fetchDetail = async () => {
    if (p.spec.mode !== "edit") return;
    setLoading(true);
    setLoadError(null);
    try {
      const detail = await api.kookChannelDetail(p.spec.channelId);
      setLoaded(detail);
      const resolvedKind: KookFormKind = detail.isCategory
        ? "category"
        : detail.kind === "voice"
          ? "voice"
          : detail.kind === "article"
            ? "article"
            : "text";
      setKind(resolvedKind);
      setName(detail.name);
      setParentId(detail.parentId && detail.parentId !== "0" ? detail.parentId : "");
      setTopic(detail.topic);
      setSlowMode(detail.slowMode);
      setSlowModeReply(detail.slowModeReply);
      setDefaultLayout(detail.defaultLayout === 2 ? 2 : 1);
      setSortOrder(detail.sortOrder === 2 ? 2 : 1);
      setLimitAmount(detail.limitAmount);
      setVoiceQuality(detail.voiceQuality || "2");
      setHasPassword(detail.hasPassword);
      setClearPassword(false);
      setPassword("");
      queueMicrotask(() => nameInput?.focus());
    } catch (e) {
      setLoadError(errorText(e));
    } finally {
      setLoading(false);
    }
  };

  onMount(() => {
    if (p.spec.mode === "edit") void fetchDetail();
    else nameInput?.focus();
  });

  const buildUpdateReq = (cur: KookChannelDetail, trimmed: string): KookChannelUpdateReq | null => {
    const req: KookChannelUpdateReq = { channelId: cur.id, guildId: guildId() };
    let changed = false;
    if (cur.isCategory) {
      req.isCategory = true;
      if (trimmed !== cur.name) {
        req.name = trimmed;
        changed = true;
      }
      return changed ? req : null;
    }
    if (trimmed !== cur.name) {
      req.name = trimmed;
      changed = true;
    }
    const curParent = cur.parentId && cur.parentId !== "0" ? cur.parentId : "";
    if (parentId() !== curParent) {
      req.parentId = parentId() || "0";
      changed = true;
    }
    if ((kind() === "text" || kind() === "article") && topic() !== cur.topic) {
      req.topic = topic();
      changed = true;
    }
    if (slowMode() !== cur.slowMode) {
      req.slowMode = slowMode();
      changed = true;
    }
    if (kind() === "article") {
      if (slowModeReply() !== cur.slowModeReply) {
        req.slowModeReply = slowModeReply();
        changed = true;
      }
      if (defaultLayout() !== (cur.defaultLayout === 2 ? 2 : 1)) {
        req.defaultLayout = defaultLayout();
        changed = true;
      }
      if (sortOrder() !== (cur.sortOrder === 2 ? 2 : 1)) {
        req.sortOrder = sortOrder();
        changed = true;
      }
    }
    if (kind() === "voice") {
      if (limitAmount() !== cur.limitAmount) {
        req.limitAmount = limitAmount();
        changed = true;
      }
      if (voiceQuality() !== (cur.voiceQuality || "2")) {
        req.voiceQuality = voiceQuality();
        changed = true;
      }
      if (clearPassword()) {
        req.password = "";
        changed = true;
      } else if (password().trim()) {
        req.password = password().trim();
        changed = true;
      }
    }
    return changed ? req : null;
  };

  const title = () => {
    if (isCreate()) return isCategory() ? "创建分组" : "创建频道";
    return isCategory() ? "编辑分组" : "编辑频道";
  };

  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    if (saving() || loading()) return;
    const trimmed = name().trim();
    if (!trimmed) return void setError("名称不能为空");
    if ([...trimmed].length > KOOK_NAME_MAX) return void setError("名称超出长度限制");
    if ((kind() === "text" || kind() === "article") && [...topic()].length > KOOK_TOPIC_MAX) {
      return void setError("简介超出长度限制");
    }
    if (kind() === "voice") {
      const lim = limitAmount();
      if (!Number.isInteger(lim) || lim < 0 || lim > KOOK_VOICE_LIMIT_MAX) {
        return void setError("人数上限须在 0 至 99 之间");
      }
    }

    setSaving(true);
    setError(null);
    try {
      if (p.spec.mode === "create") {
        const access = session.access[p.spec.guildId]?.data;
        const selfId = session.me?.id;
        const addSelf = Boolean(selfId && (!access || basePerms(access) !== ALL));
        await api.kookChannelCreate({
          guildId: p.spec.guildId,
          name: trimmed,
          isCategory: isCategory(),
          ...(isCategory() ? {} : { type: kindTypeNum(kind()) }),
          ...(!isCategory() && parentId() ? { parentId: parentId() } : {}),
          ...(kind() === "article"
            ? { topic: topic(), defaultLayout: defaultLayout(), sortOrder: sortOrder() }
            : {}),
          ...(kind() === "voice"
            ? {
                limitAmount: limitAmount(),
                voiceQuality: voiceQuality(),
                ...(password().trim() ? { password: password().trim() } : {}),
              }
            : {}),
          ...(canSetPrivate() && isPrivate()
            ? {
                private: true,
                privateRoleIds: privateRoles(),
                ...(addSelf && selfId ? { privateUserIds: [selfId] } : {}),
              }
            : {}),
        });
      } else {
        const cur = loaded();
        if (!cur) return;
        const req = buildUpdateReq(cur, trimmed);
        if (req) await api.kookChannelUpdate(req);
      }
      await reloadChannels(guildId());
      p.onClose();
    } catch (err) {
      setError(errorText(err));
      if (p.spec.mode === "create") void reloadChannels(guildId());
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
        data-modal-kind={isCreate() ? "kook-channel-create" : "kook-channel-edit"}
        onSubmit={(e) => void submit(e)}
      >
        <h3 id={titleId}>{title()}</h3>

        <Show
          when={!loading() && !loadError()}
          fallback={
            <div class="cm-state-box">
              <Show when={loadError()} fallback={<p class="cm-muted">正在加载频道信息</p>}>
                {(err) => (
                  <>
                    <p class="dialog-error" role="alert">{err()}</p>
                    <button type="button" class="st-btn brand" onClick={() => void fetchDetail()}>
                      重试
                    </button>
                  </>
                )}
              </Show>
            </div>
          }
        >
          <div class="cm-scroll">
            <Show when={isCreate()}>
              <div class="cm-field">
                <div class="field-label">频道类型</div>
                <div class="cm-kind-grid" role="radiogroup" aria-label="频道类型">
                  <For each={KIND_OPTIONS}>
                    {(opt) => (
                      <button
                        type="button"
                        role="radio"
                        class="cm-kind-opt"
                        aria-checked={kind() === opt.value}
                        data-kind-option={opt.value}
                        disabled={saving()}
                        onClick={() => setKind(opt.value)}
                      >
                        <span class="cm-kind-icon">
                          {opt.value === "text" ? (
                            <KookHash size={16} />
                          ) : opt.value === "voice" ? (
                            <VoiceIcon size={16} />
                          ) : opt.value === "article" ? (
                            <ArticleIcon size={16} />
                          ) : (
                            <Folder size={16} stroke-width={1.8} />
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
                <label class="field-label" for={`${titleId}-name`}>
                  {isCategory() ? "分组名称" : "频道名称"}
                </label>
                <span class="folder-count">{[...name()].length}/{KOOK_NAME_MAX}</span>
              </div>
              <input
                id={`${titleId}-name`}
                ref={nameInput}
                class="dialog-input"
                type="text"
                maxLength={KOOK_NAME_MAX}
                value={name()}
                disabled={saving()}
                data-cm-field="name"
                onInput={(e) => {
                  setName(e.currentTarget.value);
                  if (error()) setError(null);
                }}
              />
            </div>

            <Show when={!isCategory()}>
              <div class="cm-field">
                <label class="field-label" for={`${titleId}-parent`}>所属分组</label>
                <div class="cm-select">
                  <select
                    id={`${titleId}-parent`}
                    value={parentId()}
                    disabled={saving()}
                    data-cm-field="parent"
                    onChange={(e) => setParentId(e.currentTarget.value)}
                  >
                    <option value="">无分组</option>
                    <For each={categories()}>
                      {(cat) => <option value={cat.id}>{cat.name}</option>}
                    </For>
                  </select>
                  <ChevronDown size={16} class="cm-select-arrow" />
                </div>
              </div>
            </Show>

            <KookChannelFields
              titleId={titleId}
              isCreate={isCreate()}
              kind={kind()}
              saving={saving()}
              topic={topic()}
              onTopic={setTopic}
              slowMode={slowMode()}
              onSlowMode={setSlowMode}
              slowModeReply={slowModeReply()}
              onSlowModeReply={setSlowModeReply}
              defaultLayout={defaultLayout()}
              onDefaultLayout={setDefaultLayout}
              sortOrder={sortOrder()}
              onSortOrder={setSortOrder}
              limitAmount={limitAmount()}
              onLimitAmount={setLimitAmount}
              voiceQuality={voiceQuality()}
              onVoiceQuality={setVoiceQuality}
              password={password()}
              onPassword={setPassword}
              showPw={showPw()}
              onToggleShowPw={() => setShowPw((v) => !v)}
              hasPassword={hasPassword()}
              clearPassword={clearPassword()}
              onToggleClearPassword={() => {
                setClearPassword((v) => !v);
                setPassword("");
              }}
              canSetPrivate={canSetPrivate()}
              isPrivate={isPrivate()}
              onTogglePrivate={() => setIsPrivate((v) => !v)}
              customRoles={customRoles()}
              privateRoles={privateRoles()}
              onToggleRole={(rid) =>
                setPrivateRoles((prev) =>
                  prev.includes(rid) ? prev.filter((id) => id !== rid) : [...prev, rid],
                )
              }
            />
          </div>
        </Show>

        <Show when={error()}>{(m) => <p class="dialog-error" role="alert">{m()}</p>}</Show>

        <div class="dialog-actions cm-actions">
          <button type="button" class="dialog-cancel" disabled={saving()} onClick={p.onClose}>
            取消
          </button>
          <button
            type="submit"
            class="dialog-primary"
            data-cm-submit="true"
            disabled={saving() || loading() || Boolean(loadError())}
          >
            {isCreate() ? "创建" : "保存"}
          </button>
        </div>
      </form>
    </Modal>
  );
}
