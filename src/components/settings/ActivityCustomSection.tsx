import { For, Show, createEffect, createSignal, onCleanup } from "solid-js";
import Check from "lucide-solid/icons/check";
import Eye from "lucide-solid/icons/eye";
import EyeOff from "lucide-solid/icons/eye-off";
import Pencil from "lucide-solid/icons/pencil";
import RefreshCw from "lucide-solid/icons/refresh-cw";
import Trash2 from "lucide-solid/icons/trash";
import X from "lucide-solid/icons/x";
import {
  ACTIVITY_COPY,
  CUSTOM_ACTIVITY_COPY,
  cancelRunningProcessesLoad,
  clearCustomError,
  customBusy,
  customError,
  customGames,
  deleteCustomGame,
  formatCandidateLabel,
  loadRunningProcesses,
  runningLoading,
  runningProcesses,
  saveCustomGame,
  setCustomGameHidden,
} from "../../stores/activity";
import Modal from "../common/Modal";
import { Note, Row, Section, Select } from "./parts";

function escapeAttr(value: string): string {
  if (typeof CSS !== "undefined" && typeof CSS.escape === "function") {
    return CSS.escape(value);
  }
  return value.replace(/["\\]/g, "\\$&");
}

export default function ActivityCustomSection(p: {
  onMutated: () => void;
  onEditingChange: (editing: boolean) => void;
}) {
  const [modalOpen, setModalOpen] = createSignal(false);
  const [selectedProc, setSelectedProc] = createSignal("");
  const [displayName, setDisplayName] = createSignal("");
  const [nameTouched, setNameTouched] = createSignal(false);
  const [modalError, setModalError] = createSignal<string | null>(null);

  const [editingProc, setEditingProc] = createSignal<string | null>(null);
  const [editingName, setEditingName] = createSignal("");

  let editInput: HTMLInputElement | undefined;
  let listEl: HTMLUListElement | undefined;

  const setEditing = (proc: string | null) => {
    const wasEditing = editingProc() !== null;
    const nextEditing = proc !== null;
    setEditingProc(proc);
    if (wasEditing !== nextEditing) p.onEditingChange(nextEditing);
  };

  createEffect(() => {
    const proc = editingProc();
    if (proc !== null && !customGames().some((item) => item.processName === proc)) {
      setEditing(null);
      setEditingName("");
    }
  });

  const restoreRenameFocus = (proc: string) => {
    queueMicrotask(() => {
      listEl
        ?.querySelector<HTMLButtonElement>(`li[data-process="${escapeAttr(proc)}"] [data-action="rename"]`)
        ?.focus();
    });
  };

  onCleanup(() => {
    if (editingProc() !== null) p.onEditingChange(false);
    cancelRunningProcessesLoad();
  });

  const refreshProcesses = async (resetSelection = false) => {
    setModalError(null);
    clearCustomError();
    const list = await loadRunningProcesses();
    if (!modalOpen()) return;
    if (list === null) {
      setModalError(customError());
      return;
    }
    if (list.length === 0) {
      setSelectedProc("");
      if (!nameTouched()) setDisplayName("");
      return;
    }
    const cur = selectedProc();
    const kept = !resetSelection ? list.find((item) => item.processName === cur) : undefined;
    const picked = kept ?? list[0];
    setSelectedProc(picked.processName);
    const switchedAway = !resetSelection && cur !== "" && !kept;
    if (!nameTouched() || switchedAway) {
      setDisplayName(picked.suggestedName);
      if (switchedAway) setNameTouched(false);
    }
  };

  const openModal = () => {
    setEditing(null);
    clearCustomError();
    setModalError(null);
    setSelectedProc("");
    setDisplayName("");
    setNameTouched(false);
    setModalOpen(true);
    void refreshProcesses(true);
  };

  const closeModal = () => {
    if (customBusy()) return;
    cancelRunningProcessesLoad();
    setModalOpen(false);
    setModalError(null);
    clearCustomError();
  };

  const onSelectProc = (proc: string) => {
    setSelectedProc(proc);
    setModalError(null);
    const hit = runningProcesses().find((c) => c.processName === proc);
    if (hit) {
      setDisplayName(hit.suggestedName);
      setNameTouched(false);
    }
  };

  const submitModal = async () => {
    if (customBusy() || runningLoading()) return;
    const proc = selectedProc();
    if (!proc) {
      setModalError(CUSTOM_ACTIVITY_COPY.emptyProcesses);
      return;
    }
    if (!displayName().trim()) return;
    setModalError(null);
    const ok = await saveCustomGame(proc, displayName(), false);
    if (ok) {
      setModalOpen(false);
      setModalError(null);
      p.onMutated();
    } else {
      setModalError(customError());
    }
  };

  const startRename = (processName: string, currentName: string) => {
    clearCustomError();
    setEditing(processName);
    setEditingName(currentName);
    queueMicrotask(() => {
      editInput?.focus();
      editInput?.select();
    });
  };

  const cancelRename = () => {
    if (customBusy()) return;
    const proc = editingProc();
    setEditing(null);
    setEditingName("");
    clearCustomError();
    if (proc) restoreRenameFocus(proc);
  };

  const submitRename = async (processName: string) => {
    if (customBusy() || !editingName().trim()) return;
    const ok = await saveCustomGame(processName, editingName(), true);
    if (ok) {
      setEditing(null);
      setEditingName("");
      p.onMutated();
      restoreRenameFocus(processName);
    }
  };

  const toggleHidden = async (processName: string, nextHidden: boolean) => {
    if (customBusy()) return;
    if (editingProc() === processName) setEditing(null);
    const ok = await setCustomGameHidden(processName, nextHidden);
    if (ok) p.onMutated();
  };

  const removeItem = async (processName: string) => {
    if (customBusy()) return;
    if (editingProc() === processName) setEditing(null);
    const ok = await deleteCustomGame(processName);
    if (ok) p.onMutated();
  };

  return (
    <>
      <Section
        title={CUSTOM_ACTIVITY_COPY.sectionTitle}
        notes={<Show when={!modalOpen() && customError()}>{(m) => <Note warn>{m()}</Note>}</Show>}
      >
        <Row label={CUSTOM_ACTIVITY_COPY.addRowLabel}>
          <button
            id="st-act-custom-add"
            type="button"
            class="st-btn brand"
            disabled={customBusy()}
            onClick={openModal}
          >
            {CUSTOM_ACTIVITY_COPY.addButton}
          </button>
        </Row>
        <div class="st-divider" />
        <Show
          when={customGames().length > 0}
          fallback={<div class="st-custom-empty">{ACTIVITY_COPY.emptyText}</div>}
        >
          <ul ref={listEl} class="st-custom-list">
            <For each={customGames()}>
              {(item) => {
                const isEditing = () => editingProc() === item.processName;
                return (
                  <li
                    class="st-custom-item"
                    classList={{ hidden: item.hidden, active: item.active }}
                    data-process={item.processName}
                    onKeyDown={(e) => {
                      if (isEditing() && e.key === "Escape") {
                        e.preventDefault();
                        e.stopPropagation();
                        cancelRename();
                      }
                    }}
                  >
                    <div class="st-custom-info">
                      <Show
                        when={isEditing()}
                        fallback={
                          <div class="st-custom-head">
                            <span class="st-custom-name" data-tip={item.displayName}>
                              {item.displayName}
                            </span>
                            <Show when={item.hidden}>
                              <span class="st-custom-tag muted">{CUSTOM_ACTIVITY_COPY.hiddenTag}</span>
                            </Show>
                            <Show when={!item.hidden && item.active}>
                              <span class="st-custom-tag active">{CUSTOM_ACTIVITY_COPY.activeTag}</span>
                            </Show>
                            <Show when={!item.hidden && !item.active && item.running}>
                              <span class="st-custom-tag">{CUSTOM_ACTIVITY_COPY.runningTag}</span>
                            </Show>
                          </div>
                        }
                      >
                        <input
                          ref={(el) => {
                            editInput = el;
                          }}
                          type="text"
                          class="st-custom-edit-input"
                          maxLength={32}
                          aria-label={CUSTOM_ACTIVITY_COPY.nameLabel}
                          value={editingName()}
                          disabled={customBusy()}
                          onInput={(e) => {
                            clearCustomError();
                            setEditingName(e.currentTarget.value);
                          }}
                          onKeyDown={(e) => {
                            if (e.key === "Enter" && !e.isComposing) {
                              e.preventDefault();
                              e.stopPropagation();
                              if (!editingName().trim()) return;
                              void submitRename(item.processName);
                            }
                          }}
                        />
                      </Show>
                      <div class="st-custom-proc">{item.processName}</div>
                    </div>

                    <div class="st-custom-actions">
                      <Show
                        when={isEditing()}
                        fallback={
                          <>
                            <button
                              type="button"
                              class="icon-btn st-custom-action"
                              data-action="rename"
                              aria-label={CUSTOM_ACTIVITY_COPY.renameTip}
                              data-tip={CUSTOM_ACTIVITY_COPY.renameTip}
                              disabled={customBusy()}
                              onClick={() => startRename(item.processName, item.displayName)}
                            >
                              <Pencil size={15} />
                            </button>
                            <button
                              type="button"
                              class="icon-btn st-custom-action"
                              classList={{ on: item.hidden }}
                              data-action="toggle-hidden"
                              aria-label={item.hidden ? CUSTOM_ACTIVITY_COPY.showTip : CUSTOM_ACTIVITY_COPY.hideTip}
                              data-tip={item.hidden ? CUSTOM_ACTIVITY_COPY.showTip : CUSTOM_ACTIVITY_COPY.hideTip}
                              aria-pressed={item.hidden}
                              disabled={customBusy()}
                              onClick={() => void toggleHidden(item.processName, !item.hidden)}
                            >
                              <Show when={item.hidden} fallback={<Eye size={15} />}>
                                <EyeOff size={15} />
                              </Show>
                            </button>
                            <button
                              type="button"
                              class="icon-btn st-custom-action danger"
                              data-action="delete"
                              aria-label={CUSTOM_ACTIVITY_COPY.deleteTip}
                              data-tip={CUSTOM_ACTIVITY_COPY.deleteTip}
                              disabled={customBusy()}
                              onClick={() => void removeItem(item.processName)}
                            >
                              <Trash2 size={15} />
                            </button>
                          </>
                        }
                      >
                        <button
                          type="button"
                          class="icon-btn st-custom-action brand"
                          data-action="save-rename"
                          aria-label={CUSTOM_ACTIVITY_COPY.saveRenameTip}
                          data-tip={CUSTOM_ACTIVITY_COPY.saveRenameTip}
                          disabled={customBusy() || !editingName().trim()}
                          onClick={() => void submitRename(item.processName)}
                        >
                          <Check size={15} />
                        </button>
                        <button
                          type="button"
                          class="icon-btn st-custom-action"
                          data-action="cancel-rename"
                          aria-label={CUSTOM_ACTIVITY_COPY.cancelRenameTip}
                          data-tip={CUSTOM_ACTIVITY_COPY.cancelRenameTip}
                          disabled={customBusy()}
                          onClick={cancelRename}
                        >
                          <X size={15} />
                        </button>
                      </Show>
                    </div>
                  </li>
                );
              }}
            </For>
          </ul>
        </Show>
      </Section>

      <Show when={modalOpen()}>
        <Modal labelledby="st-act-custom-modal-title" onClose={closeModal} dismissOutside>
          <div class="dialog st-custom-dialog">
            <h3 id="st-act-custom-modal-title">{CUSTOM_ACTIVITY_COPY.modalTitle}</h3>
            <div class="st-custom-form">
              <div class="st-custom-field">
                <label class="field-label" for="st-act-proc-select">
                  {CUSTOM_ACTIVITY_COPY.processLabel}
                </label>
                <div class="st-custom-proc-row">
                  <Select
                    id="st-act-proc-select"
                    label={CUSTOM_ACTIVITY_COPY.processLabel}
                    value={selectedProc()}
                    disabled={runningLoading() || customBusy() || runningProcesses().length === 0}
                    onChange={onSelectProc}
                  >
                    <Show
                      when={!runningLoading()}
                      fallback={<option value="">{CUSTOM_ACTIVITY_COPY.loadingProcesses}</option>}
                    >
                      <Show
                        when={runningProcesses().length > 0}
                        fallback={<option value="">{CUSTOM_ACTIVITY_COPY.emptyProcesses}</option>}
                      >
                        <For each={runningProcesses()}>
                          {(candidate) => (
                            <option value={candidate.processName}>
                              {formatCandidateLabel(candidate)}
                            </option>
                          )}
                        </For>
                      </Show>
                    </Show>
                  </Select>
                  <button
                    type="button"
                    class="icon-btn st-custom-refresh"
                    aria-label={CUSTOM_ACTIVITY_COPY.refreshTip}
                    data-tip={CUSTOM_ACTIVITY_COPY.refreshTip}
                    disabled={runningLoading() || customBusy()}
                    onClick={() => void refreshProcesses(false)}
                  >
                    <RefreshCw size={15} classList={{ "st-spin": runningLoading() }} />
                  </button>
                </div>
              </div>

              <div class="st-custom-field">
                <label class="field-label" for="st-act-custom-name">
                  {CUSTOM_ACTIVITY_COPY.nameLabel}
                </label>
                <input
                  id="st-act-custom-name"
                  type="text"
                  class="dialog-input"
                  maxLength={32}
                  placeholder={CUSTOM_ACTIVITY_COPY.namePlaceholder}
                  aria-label={CUSTOM_ACTIVITY_COPY.nameLabel}
                  value={displayName()}
                  disabled={customBusy()}
                  onInput={(e) => {
                    setNameTouched(true);
                    setDisplayName(e.currentTarget.value);
                    setModalError(null);
                  }}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" && !e.isComposing) {
                      e.preventDefault();
                      void submitModal();
                    }
                  }}
                />
              </div>

              <Show when={modalError()}>{(m) => <Note warn>{m()}</Note>}</Show>
            </div>

            <div class="dialog-actions">
              <button type="button" class="dialog-cancel" disabled={customBusy()} onClick={closeModal}>
                {CUSTOM_ACTIVITY_COPY.cancel}
              </button>
              <button
                type="button"
                class="dialog-primary"
                disabled={customBusy() || runningLoading() || !selectedProc() || !displayName().trim()}
                onClick={() => void submitModal()}
              >
                {CUSTOM_ACTIVITY_COPY.save}
              </button>
            </div>
          </div>
        </Modal>
      </Show>
    </>
  );
}
