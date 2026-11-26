import { For, Show, onCleanup, onMount } from "solid-js";
import Keyboard from "lucide-solid/icons/keyboard";
import X from "lucide-solid/icons/x";
import { bindHotkey, capture, hotkeys, keysLabel, refreshHotkeys, rejectKey, startRecording, statusText, stopRecording, targetGroups } from "../../stores/hotkey";
import { Note, Row, Section } from "./parts";

export default function HotkeySettings() {
  onMount(() => void refreshHotkeys());

  const onKey = (e: KeyboardEvent) => {
    const action = hotkeys.recording;
    if (!action) return;
    e.preventDefault();
    e.stopPropagation();
    e.stopImmediatePropagation();
    if (e.type !== "keydown" || e.repeat) return;
    if (e.key === "Escape" && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey) {
      void stopRecording();
      return;
    }
    const c = capture(e);
    if (!c) return;
    if ("unsupported" in c) rejectKey();
    else void bindHotkey(action, c.combo);
  };
  const onBlur = () => void stopRecording();
  document.addEventListener("keydown", onKey, true);
  document.addEventListener("keyup", onKey, true);
  window.addEventListener("blur", onBlur);
  onCleanup(() => {
    document.removeEventListener("keydown", onKey, true);
    document.removeEventListener("keyup", onKey, true);
    window.removeEventListener("blur", onBlur);
    void stopRecording();
  });

  return (
    <>
      <Show when={hotkeys.rejected}>{(m) => <Note warn>{m()}</Note>}</Show>
      <Show when={hotkeys.error}>{(m) => <Note warn>{m()}</Note>}</Show>
      <Show when={hotkeys.targets.length === 0}><Note>暂无可设置的快捷键。</Note></Show>
      <For each={targetGroups()}>
        {(g) => (
          <Section title={g.group}>
            <For each={g.targets}>
              {(a) => {
                const entry = () => hotkeys.entries[a.id];
                const recording = () => hotkeys.recording === a.id;
                const problem = () => statusText(entry());
                return (
                  <Row label={a.name} desc={problem() ?? undefined}>
                    <div class="st-hotkey">
                      <button
                        class="st-hotkey-key"
                        classList={{ active: recording(), warn: Boolean(problem()) && !recording(), empty: !entry() && !recording() }}
                        aria-label={recording() ? "请按下组合键" : entry() ? `修改${a.name}快捷键` : `设置${a.name}快捷键`}
                        aria-pressed={recording()}
                        onClick={() => (recording() ? void stopRecording() : void startRecording(a.id))}
                      >
                        <Keyboard size={16} />
                        <span>{recording() ? "请按下组合键" : entry() ? keysLabel(entry()!.keys) : "未设置"}</span>
                      </button>
                      <Show when={entry() && !recording()}>
                        <button class="icon-btn st-hotkey-clear" data-tip="清除" aria-label={`清除${a.name}快捷键`} onClick={() => void bindHotkey(a.id, null)}>
                          <X size={16} />
                        </button>
                      </Show>
                    </div>
                  </Row>
                );
              }}
            </For>
          </Section>
        )}
      </For>
    </>
  );
}
