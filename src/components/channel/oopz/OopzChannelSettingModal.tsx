import { Show, createMemo, createSignal, createUniqueId, onMount } from "solid-js";
import {
  api,
  errorText,
  type OopzChannelSetting,
  type OopzMemberItem,
} from "../../../lib/api";
import { loadAccess, reloadChannels, session } from "../../../stores/session";
import Modal from "../../common/Modal";
import OopzSettingBasicTab from "./OopzSettingBasicTab";
import OopzSettingPermsTab from "./OopzSettingPermsTab";
import {
  OOPZ_NAME_MAX,
  OOPZ_VOICE_LIMIT_DEFAULT,
  OOPZ_VOICE_LIMIT_MAX,
  OOPZ_VOICE_LIMIT_MIN,
  ensureOwnerRole,
  ownerRoleIdOf,
  toggleOopzAccessControl,
  toggleOopzRole,
  validateOopzPassword,
  wouldOopzSelfLock,
} from "./oopzChannelMeta";

export default function OopzChannelSettingModal(p: {
  area: string;
  channelId: string;
  initialName: string;
  isHome: boolean;
  onClose: () => void;
}) {
  const titleId = createUniqueId();
  const [tab, setTab] = createSignal<"basic" | "perms">("basic");
  const [loading, setLoading] = createSignal(true);
  const [loadError, setLoadError] = createSignal<string | null>(null);
  const [saving, setSaving] = createSignal(false);
  const [error, setError] = createSignal<string | null>(null);

  const [channelType, setChannelType] = createSignal<"TEXT" | "VOICE" | "ARTICLE">("TEXT");
  const [name, setName] = createSignal(p.initialName);
  const [textGapSecond, setTextGapSecond] = createSignal(0);
  const [articleGapSecond, setArticleGapSecond] = createSignal(0);
  const [commentGapSecond, setCommentGapSecond] = createSignal(0);
  const [maxMember, setMaxMember] = createSignal(OOPZ_VOICE_LIMIT_DEFAULT);
  const [voiceQuality, setVoiceQuality] = createSignal("64k");
  const [voiceDelay, setVoiceDelay] = createSignal("LOW");
  const [hasPassword, setHasPassword] = createSignal(false);
  const [password, setPassword] = createSignal("");

  const [accessEnabled, setAccessEnabled] = createSignal(false);
  const [accessibleRoles, setAccessibleRoles] = createSignal<number[]>([]);
  const [accessibleMembers, setAccessibleMembers] = createSignal<OopzMemberItem[]>([]);

  const [textControlEnabled, setTextControlEnabled] = createSignal(false);
  const [textRoles, setTextRoles] = createSignal<number[]>([]);
  const [voiceControlEnabled, setVoiceControlEnabled] = createSignal(false);
  const [voiceRoles, setVoiceRoles] = createSignal<number[]>([]);
  const [articleControlEnabled, setArticleControlEnabled] = createSignal(false);
  const [articleRoles, setArticleRoles] = createSignal<number[]>([]);

  const access = createMemo(() => session.access[p.area]?.data);
  const selfUid = createMemo(() => session.oopz?.uid ?? "");
  const ownerRoleId = createMemo(() => ownerRoleIdOf(access()));
  const allRoles = createMemo(() => access()?.roles ?? []);
  const lockedMemberUid = createMemo(() => {
    const uid = selfUid();
    if (!uid || !accessEnabled()) return undefined;
    const nextMembers = accessibleMembers()
      .map((m) => m.uid)
      .filter((id) => id !== uid);
    return wouldOopzSelfLock(access(), uid, accessEnabled(), accessibleRoles(), nextMembers)
      ? uid
      : undefined;
  });

  const hydrate = (s: OopzChannelSetting) => {
    const t = s.type.toUpperCase();
    setChannelType(t === "VOICE" ? "VOICE" : t === "ARTICLE" ? "ARTICLE" : "TEXT");
    setName(s.name);
    setTextGapSecond(s.textGapSecond);
    setArticleGapSecond(s.articleGapSecond);
    setCommentGapSecond(s.commentGapSecond);
    setMaxMember(
      s.maxMember >= OOPZ_VOICE_LIMIT_MIN && s.maxMember <= OOPZ_VOICE_LIMIT_MAX
        ? s.maxMember
        : OOPZ_VOICE_LIMIT_DEFAULT,
    );
    setVoiceQuality(s.voiceQuality || "64k");
    setVoiceDelay(s.voiceDelay || "LOW");
    setHasPassword(s.hasPassword);
    setPassword(s.password || "");

    const ownerId = ownerRoleId();
    const nextAccess = !p.isHome && s.accessControlEnabled;
    setAccessEnabled(nextAccess);
    setAccessibleRoles(
      nextAccess ? ensureOwnerRole(s.accessibleRoles, ownerId) : [...s.accessibleRoles],
    );
    setAccessibleMembers(
      s.accessibleMemberItems.length > 0
        ? s.accessibleMemberItems
        : s.accessibleMembers.map((uid) => ({ uid, name: "", nickname: "", pid: "", avatar: "" })),
    );

    setTextControlEnabled(s.textControlEnabled);
    setTextRoles(s.textControlEnabled ? ensureOwnerRole(s.textRoles, ownerId) : [...s.textRoles]);
    setVoiceControlEnabled(s.voiceControlEnabled);
    setVoiceRoles(
      s.voiceControlEnabled ? ensureOwnerRole(s.voiceRoles, ownerId) : [...s.voiceRoles],
    );
    setArticleControlEnabled(s.articleControlEnabled);
    setArticleRoles(
      s.articleControlEnabled ? ensureOwnerRole(s.articleRoles, ownerId) : [...s.articleRoles],
    );
  };

  const fetchSetting = async () => {
    setLoading(true);
    setLoadError(null);
    try {
      hydrate(await api.oopzChannelSettingGet(p.channelId, p.area));
    } catch (e) {
      setLoadError(errorText(e));
    } finally {
      setLoading(false);
    }
  };

  onMount(() => {
    void fetchSetting();
  });

  const clearError = () => {
    if (error()) setError(null);
  };
  const toggleRoleList = (set: (fn: (prev: number[]) => number[]) => void) => (rid: number) =>
    set((prev) => toggleOopzRole(prev, rid, ownerRoleId()));
  const toggleControl =
    (
      cur: () => boolean,
      setOn: (v: boolean) => void,
      setRoles: (fn: (prev: number[]) => number[]) => void,
    ) =>
    () => {
      const next = !cur();
      setOn(next);
      if (next) setRoles((prev) => ensureOwnerRole(prev, ownerRoleId()));
    };

  const onToggleAccessControl = () => {
    if (p.isHome || saving()) return;
    clearError();
    const res = toggleOopzAccessControl(
      !accessEnabled(),
      accessibleRoles(),
      accessibleMembers().map((m) => m.uid),
      { isMaster: Boolean(access()?.master), selfUid: selfUid(), ownerRoleId: ownerRoleId() },
    );
    setAccessEnabled(res.accessControlEnabled);
    setAccessibleRoles(res.accessibleRoles);
    if (res.addedSelf && session.oopz) {
      const me = session.oopz;
      setAccessibleMembers((prev) =>
        prev.some((m) => m.uid === me.uid)
          ? prev
          : [...prev, { uid: me.uid, name: me.name, nickname: "", pid: me.pid, avatar: me.avatar }],
      );
    }
  };

  const onToggleAccessibleRole = (rid: number) => {
    const nextRoles = toggleOopzRole(accessibleRoles(), rid, ownerRoleId());
    if (wouldOopzSelfLock(access(), selfUid(), accessEnabled(), nextRoles, accessibleMembers().map((m) => m.uid))) {
      return void setError("不可移除自身访问权限");
    }
    clearError();
    setAccessibleRoles(nextRoles);
  };

  const onRemoveMember = (uid: string) => {
    const nextMembers = accessibleMembers().filter((x) => x.uid !== uid);
    if (wouldOopzSelfLock(access(), selfUid(), accessEnabled(), accessibleRoles(), nextMembers.map((m) => m.uid))) {
      return void setError("不可移除自身访问权限");
    }
    clearError();
    setAccessibleMembers(nextMembers);
  };

  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    if (saving() || loading()) return;
    const trimmed = name().trim();
    if (!trimmed) {
      setError("频道名称不能为空");
      return void setTab("basic");
    }
    if ([...trimmed].length > OOPZ_NAME_MAX) {
      setError("频道名称超出长度限制");
      return void setTab("basic");
    }
    if (channelType() === "VOICE") {
      const lim = maxMember();
      if (!Number.isInteger(lim) || lim < OOPZ_VOICE_LIMIT_MIN || lim > OOPZ_VOICE_LIMIT_MAX) {
        setError("人数上限须在 1 至 100 之间");
        return void setTab("basic");
      }
      const pwErr = validateOopzPassword(hasPassword(), password());
      if (pwErr) {
        setError(pwErr);
        return void setTab("basic");
      }
    }

    const ownerId = ownerRoleId();
    const nextAccessEnabled = p.isHome ? false : accessEnabled();
    const nextAccessibleRoles = nextAccessEnabled
      ? ensureOwnerRole(accessibleRoles(), ownerId)
      : accessibleRoles();
    const nextMemberUids = accessibleMembers().map((m) => m.uid);
    if (
      wouldOopzSelfLock(
        access(),
        selfUid(),
        nextAccessEnabled,
        nextAccessibleRoles,
        nextMemberUids,
      )
    ) {
      setError("不可移除自身访问权限");
      return void setTab("perms");
    }

    setSaving(true);
    setError(null);
    try {
      await api.oopzChannelSettingEdit({
        area: p.area,
        channel: p.channelId,
        name: trimmed,
        ...(channelType() === "TEXT" || channelType() === "VOICE"
          ? {
              textGapSecond: textGapSecond(),
              textControlEnabled: textControlEnabled(),
              textRoles: textControlEnabled() ? ensureOwnerRole(textRoles(), ownerId) : textRoles(),
            }
          : {}),
        ...(channelType() === "VOICE"
          ? {
              maxMember: maxMember(),
              voiceQuality: voiceQuality(),
              voiceDelay: voiceDelay(),
              hasPassword: hasPassword(),
              password: hasPassword() ? password() : "",
              voiceControlEnabled: voiceControlEnabled(),
              voiceRoles: voiceControlEnabled()
                ? ensureOwnerRole(voiceRoles(), ownerId)
                : voiceRoles(),
            }
          : {}),
        ...(channelType() === "ARTICLE"
          ? {
              articleGapSecond: articleGapSecond(),
              commentGapSecond: commentGapSecond(),
              articleControlEnabled: articleControlEnabled(),
              articleRoles: articleControlEnabled()
                ? ensureOwnerRole(articleRoles(), ownerId)
                : articleRoles(),
            }
          : {}),
        accessControlEnabled: nextAccessEnabled,
        accessibleRoles: nextAccessibleRoles,
        accessibleMembers: nextMemberUids,
      });
      await Promise.all([reloadChannels(p.area), loadAccess(p.area, true)]);
      p.onClose();
    } catch (err) {
      setError(errorText(err));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal onClose={() => !saving() && p.onClose()} labelledby={titleId} dismissOutside={!saving()}>
      <form
        class="dialog cm-dialog cm-setting-dialog"
        data-modal-kind="oopz-channel-setting"
        data-channel-id={p.channelId}
        onSubmit={(e) => void submit(e)}
      >
        <h3 id={titleId}>频道设置</h3>

        <div class="sub-tabs cm-tabs" role="tablist" aria-label="频道设置分类">
          <button
            type="button"
            role="tab"
            class="sub-tab"
            aria-selected={tab() === "basic"}
            data-oopz-tab="basic"
            onClick={() => setTab("basic")}
          >
            基础设置
          </button>
          <button
            type="button"
            role="tab"
            class="sub-tab"
            aria-selected={tab() === "perms"}
            data-oopz-tab="perms"
            onClick={() => setTab("perms")}
          >
            权限设置
          </button>
        </div>

        <Show
          when={!loading() && !loadError()}
          fallback={
            <div class="cm-state-box">
              <Show when={loadError()} fallback={<p class="cm-muted">正在加载频道设置</p>}>
                {(err) => (
                  <>
                    <p class="dialog-error" role="alert">{err()}</p>
                    <button type="button" class="st-btn brand" onClick={() => void fetchSetting()}>
                      重试
                    </button>
                  </>
                )}
              </Show>
            </div>
          }
        >
          <div class="cm-scroll">
            <Show when={tab() === "basic"}>
              <OopzSettingBasicTab
                titleId={titleId}
                channelType={channelType()}
                saving={saving()}
                name={name()}
                onName={(v) => {
                  setName(v);
                  clearError();
                }}
                textGapSecond={textGapSecond()}
                onTextGapSecond={setTextGapSecond}
                articleGapSecond={articleGapSecond()}
                onArticleGapSecond={setArticleGapSecond}
                commentGapSecond={commentGapSecond()}
                onCommentGapSecond={setCommentGapSecond}
                maxMember={maxMember()}
                onMaxMember={setMaxMember}
                voiceQuality={voiceQuality()}
                onVoiceQuality={setVoiceQuality}
                voiceDelay={voiceDelay()}
                onVoiceDelay={setVoiceDelay}
                hasPassword={hasPassword()}
                onToggleHasPassword={() => {
                  setHasPassword((v) => !v);
                  clearError();
                }}
                password={password()}
                onPassword={(v) => {
                  setPassword(v);
                  clearError();
                }}
              />
            </Show>

            <Show when={tab() === "perms"}>
              <OopzSettingPermsTab
                area={p.area}
                channelType={channelType()}
                isHome={p.isHome}
                hasPassword={hasPassword()}
                saving={saving()}
                allRoles={allRoles()}
                ownerRoleId={ownerRoleId()}
                accessEnabled={accessEnabled()}
                onToggleAccess={onToggleAccessControl}
                accessibleRoles={accessibleRoles()}
                onToggleAccessibleRole={onToggleAccessibleRole}
                accessibleMembers={accessibleMembers()}
                lockedMemberUid={lockedMemberUid()}
                onAddMember={(m) =>
                  setAccessibleMembers((prev) =>
                    prev.some((x) => x.uid === m.uid) ? prev : [...prev, m],
                  )
                }
                onRemoveMember={onRemoveMember}
                textControlEnabled={textControlEnabled()}
                onToggleTextControl={toggleControl(textControlEnabled, setTextControlEnabled, setTextRoles)}
                textRoles={textRoles()}
                onToggleTextRole={toggleRoleList(setTextRoles)}
                voiceControlEnabled={voiceControlEnabled()}
                onToggleVoiceControl={toggleControl(voiceControlEnabled, setVoiceControlEnabled, setVoiceRoles)}
                voiceRoles={voiceRoles()}
                onToggleVoiceRole={toggleRoleList(setVoiceRoles)}
                articleControlEnabled={articleControlEnabled()}
                onToggleArticleControl={toggleControl(
                  articleControlEnabled,
                  setArticleControlEnabled,
                  setArticleRoles,
                )}
                articleRoles={articleRoles()}
                onToggleArticleRole={toggleRoleList(setArticleRoles)}
              />
            </Show>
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
            保存
          </button>
        </div>
      </form>
    </Modal>
  );
}
