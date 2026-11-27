import { For, Show, createSignal, onCleanup, onMount, type JSX } from "solid-js";
import CircleDot from "lucide-solid/icons/circle-dot";
import Gamepad2 from "lucide-solid/icons/gamepad-2";
import HardDrive from "lucide-solid/icons/hard-drive";
import Headphones from "lucide-solid/icons/headphones";
import Keyboard from "lucide-solid/icons/keyboard";
import LogOut from "lucide-solid/icons/log-out";
import Mic from "lucide-solid/icons/mic";
import Palette from "lucide-solid/icons/palette";
import User from "lucide-solid/icons/user";
import X from "lucide-solid/icons/x";
import { logoutAll, logoutKook, logoutOopz, openPlatformLogin, session } from "../../stores/session";
import { setUi, ui } from "../../stores/ui";
import { DENOISE_MODES, applyDenoise, agoraFallback, mic, denoise, denoiseMode, setDenoise, deviceOptions, shownSelection, loadInputs, inputs, selectInput, loadOutputs, outputs, selectOutput, output, setMasterVolume, setMicGain, micTest, stopMicTest, toggleMicTest, voiceActive } from "../../stores/voice";
import Avatar from "../common/Avatar";
import Modal from "../common/Modal";
import { effects, setEffectVolume } from "../../stores/effects";
import ActivitySettings from "./ActivitySettings";
import StorageSettings from "./StorageSettings";
import HotkeySettings from "./HotkeySettings";
import { Note, Row, Section, Select, Slider, Switch } from "./parts";
import type { DenoiseMode } from "../../lib/api";
import { setThemeMode, themeError, themeMode, type ThemeMode } from "../../stores/theme";

type Page = "account" | "activity" | "voice" | "appearance" | "hotkey" | "storage";
const PAGES: { id: Page; name: string; group: string; icon: () => JSX.Element }[] = [
  { id: "account", name: "账号设置", group: "个人设置", icon: () => <User size={18} /> },
  { id: "activity", name: "动态", group: "个人设置", icon: () => <Gamepad2 size={18} /> },
  { id: "voice", name: "语音设置", group: "个人设置", icon: () => <Mic size={18} /> },
  { id: "appearance", name: "外观", group: "应用设置", icon: () => <Palette size={18} /> },
  { id: "hotkey", name: "快捷键", group: "应用设置", icon: () => <Keyboard size={18} /> },
  { id: "storage", name: "数据存储", group: "应用设置", icon: () => <HardDrive size={18} /> },
];

export default function Settings() {
  const [confirming, setConfirming] = createSignal(false);
  const [busy, setBusy] = createSignal(false);
  const close = () => setUi("settings", null);
  const title = () => PAGES.find((x) => x.id === ui.settings)?.name ?? "";
  let panel!: HTMLDivElement;
  const back = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  onMount(() => document.getElementById(`st-tab-${ui.settings}`)?.focus());
  onCleanup(() => {
    if (session.phase !== "ready") return;
    if (back?.isConnected) back.focus();
    else document.querySelector<HTMLElement>(".me-entry")?.focus();
  });
  const onKey = (e: KeyboardEvent) => {
    if (e.defaultPrevented || (e.target instanceof Element && e.target.closest("dialog[open]"))) return;
    if (e.key === "Escape") { e.preventDefault(); close(); return; }
    if (e.key !== "Tab") return;
    const items = [...panel.querySelectorAll<HTMLElement>(
      'button:not(:disabled):not([tabindex="-1"]), a[href]:not([tabindex="-1"]), input:not(:disabled):not([tabindex="-1"]), select:not(:disabled):not([tabindex="-1"]), textarea:not(:disabled):not([tabindex="-1"]), [role="slider"]:not([tabindex="-1"]), [tabindex]:not([tabindex="-1"]):not(:disabled)',
    )].filter((el) => el.checkVisibility());
    const first = items[0], last = items[items.length - 1];
    if (!first || !last) return;
    const active = document.activeElement as HTMLElement | null;
    if (!active || !items.includes(active)) {
      e.preventDefault();
      (e.shiftKey ? last : first).focus();
      return;
    }
    if (e.shiftKey && active === first) { e.preventDefault(); last.focus(); }
    else if (!e.shiftKey && active === last) { e.preventDefault(); first.focus(); }
  };

  const navKey = (e: KeyboardEvent) => {
    let next: (typeof PAGES)[number] | undefined;
    if (e.key === "ArrowDown" || e.key === "ArrowUp") {
      const i = PAGES.findIndex((x) => x.id === ui.settings);
      next = PAGES[(i + (e.key === "ArrowDown" ? 1 : PAGES.length - 1)) % PAGES.length];
    } else if (e.key === "Home") {
      next = PAGES[0];
    } else if (e.key === "End") {
      next = PAGES[PAGES.length - 1];
    } else {
      return;
    }
    e.preventDefault();
    setUi("settings", next.id);
    document.getElementById(`st-tab-${next.id}`)?.focus();
  };

  const doLogout = async () => {
    setBusy(true);
    await logoutAll();
  };

  return (
    <div ref={panel} class="settings" role="dialog" aria-modal="true" aria-label="设置" onKeyDown={onKey}>
      <nav class="st-nav" aria-label="设置">
        <div class="st-nav-inner">
          <div class="st-nav-tabs" role="tablist" aria-orientation="vertical" onKeyDown={navKey}>
            <For each={PAGES}>
              {(x, i) => (
                <>
                  <Show when={i() === 0 || PAGES[i() - 1].group !== x.group}><div class="st-nav-group">{x.group}</div></Show>
                  <button
                    id={`st-tab-${x.id}`}
                    role="tab"
                    class="st-nav-item"
                    classList={{ active: ui.settings === x.id }}
                    aria-selected={ui.settings === x.id}
                    aria-controls="st-tabpanel"
                    tabIndex={ui.settings === x.id ? 0 : -1}
                    onClick={() => setUi("settings", x.id)}
                  >
                    {x.icon()}
                    <span>{x.name}</span>
                  </button>
                </>
              )}
            </For>
          </div>
          <div class="st-nav-line" role="separator" />
          <button class="st-nav-item danger" onClick={() => setConfirming(true)}>
            <LogOut size={18} />
            <span>退出登录</span>
          </button>
        </div>
      </nav>
      <main class="st-main">
        <div id="st-tabpanel" class="st-page" role="tabpanel" aria-labelledby={`st-tab-${ui.settings}`}>
          <header class="st-header">
            <h1>{title()}</h1>
            <button class="st-close" data-tip="关闭" aria-label="关闭" onClick={close}>
              <X size={20} />
              <kbd>Esc</kbd>
            </button>
          </header>
          <Show when={ui.settings === "account"}><AccountSettings /></Show>
          <Show when={ui.settings === "activity"}><ActivitySettings /></Show>
          <Show when={ui.settings === "voice"}><VoiceSettings /></Show>
          <Show when={ui.settings === "appearance"}><AppearanceSettings /></Show>
          <Show when={ui.settings === "hotkey"}><HotkeySettings /></Show>
          <Show when={ui.settings === "storage"}><StorageSettings /></Show>
        </div>
      </main>

      <Show when={confirming()}>
        <Modal alert labelledby="logout-title" onClose={() => !busy() && setConfirming(false)} dismissOutside>
          <div class="dialog">
            <h3 id="logout-title">退出登录</h3>
            <p>确认退出已登录账号？</p>
            <div class="dialog-actions">
              <button class="dialog-cancel" disabled={busy()} onClick={() => setConfirming(false)}>取消</button>
              <button class="dialog-danger" disabled={busy()} onClick={doLogout}>退出登录</button>
            </div>
          </div>
        </Modal>
      </Show>
    </div>
  );
}

function AccountSettings() {
  let kookLoginBtn: HTMLButtonElement | undefined;
  let oopzLoginBtn: HTMLButtonElement | undefined;
  return (
    <Section title="平台账号">
      <div class="st-row">
        <Show
          when={session.me}
          fallback={
            <div class="st-acct-icon" aria-hidden="true">
              <Headphones size={18} />
            </div>
          }
        >
          {(me) => <Avatar user={me()} size={40} />}
        </Show>
        <div class="st-row-text">
          <span class="st-row-label">
            <Show when={session.me} fallback="KOOK">
              {(me) => (
                <>
                  {me().name}
                  <Show when={me().tag}><span class="st-profile-tag">#{me().tag}</span></Show>
                </>
              )}
            </Show>
          </span>
          <div class={`st-row-desc ${!session.me && session.notice ? "warn" : ""}`}>
            {session.me ? `KOOK ID ${session.me.id}` : session.notice || "未登录"}
          </div>
        </div>
        <div class="st-row-ctl">
          <Show
            when={session.me}
            fallback={
              <button ref={kookLoginBtn} type="button" class="st-btn brand" onClick={() => openPlatformLogin("kook")}>登录</button>
            }
          >
            <button
              type="button"
              class="st-btn danger"
              onClick={() => {
                void logoutKook();
                queueMicrotask(() => {
                  if (kookLoginBtn?.isConnected) kookLoginBtn.focus();
                });
              }}
            >
              退出登录
            </button>
          </Show>
        </div>
      </div>

      <div class="st-divider" />

      <div class="st-row">
        <Show
          when={session.oopz}
          fallback={
            <div class="st-acct-icon" aria-hidden="true">
              <CircleDot size={18} />
            </div>
          }
        >
          {(oopz) => (
            <Avatar
              user={{ id: oopz().uid, name: oopz().name || "OOPZ", avatar: oopz().avatar || undefined, online: true }}
              size={40}
            />
          )}
        </Show>
        <div class="st-row-text">
          <span class="st-row-label">{session.oopz ? session.oopz.name || "OOPZ 账号" : "OOPZ"}</span>
          <div class={`st-row-desc ${!session.oopz && session.oopzNotice ? "warn" : ""}`}>
            {session.oopz
              ? `OOPZ ID ${session.oopz.pid || session.oopz.uid}`
              : session.oopzNotice || "未登录"}
          </div>
        </div>
        <div class="st-row-ctl">
          <Show
            when={session.oopz}
            fallback={
              <button ref={oopzLoginBtn} type="button" class="st-btn brand" onClick={() => openPlatformLogin("oopz")}>登录</button>
            }
          >
            <button
              type="button"
              class="st-btn danger"
              onClick={() => {
                void logoutOopz();
                queueMicrotask(() => {
                  if (oopzLoginBtn?.isConnected) oopzLoginBtn.focus();
                });
              }}
            >
              退出登录
            </button>
          </Show>
        </div>
      </div>
    </Section>
  );
}

function AppearanceSettings() {
  return (
    <Section title="主题" notes={<Show when={themeError()}>{(message) => <Note warn>{message()}</Note>}</Show>}>
      <Row label="颜色模式" for="st-theme">
        <Select id="st-theme" label="颜色模式" value={themeMode()} onChange={(mode) => void setThemeMode(mode as ThemeMode)}>
          <option value="light">亮色</option>
          <option value="dark">暗色</option>
          <option value="system">跟随系统</option>
        </Select>
      </Row>
    </Section>
  );
}

function VoiceSettings() {
  onMount(() => {
    void loadInputs();
    void loadOutputs();
  });
  onCleanup(() => void stopMicTest());
  return (
    <>
      <Section
        title="设备和音量"
        notes={
          <>
            <Show when={inputs.error}>{(m) => <Note warn>{m()}</Note>}</Show>
            <Show when={!inputs.error && !inputs.loading && inputs.devices.length === 0}><Note warn>没有找到麦克风。</Note></Show>
            <Show when={outputs.error}>{(m) => <Note warn>{m()}</Note>}</Show>
            <Show when={!outputs.error && !outputs.loading && outputs.devices.length === 0}><Note warn>没有找到扬声器。</Note></Show>
            <Show when={micTest.error}>{(m) => <Note warn>{m()}</Note>}</Show>
            <Show when={mic.message}>{(m) => <Note warn>{m()}</Note>}</Show>
          </>
        }
      >
        <Row label="输入设备" for="st-input">
          <Select id="st-input" label="输入设备" disabled={inputs.loading} value={shownSelection(inputs) ?? ""} onChange={(v) => void selectInput(v || null)}>
            <option value="">系统默认</option>
            <For each={deviceOptions(inputs)}>{(d) => <option value={d.id} title={d.title}>{d.label}</option>}</For>
          </Select>
        </Row>
        <Row label="输出设备" for="st-output">
          <Select id="st-output" label="输出设备" disabled={outputs.loading} value={shownSelection(outputs) ?? ""} onChange={(v) => void selectOutput(v || null)}>
            <option value="">系统默认</option>
            <For each={deviceOptions(outputs)}>{(d) => <option value={d.id} title={d.title}>{d.label}</option>}</For>
          </Select>
        </Row>
        <div class="st-divider" />
        <Row label="麦克风输入音量">
          <Slider label="麦克风输入音量" max={200} value={output.gain} onInput={(v) => void setMicGain(v)} />
        </Row>
        <Row label="语音输出音量">
          <Slider label="语音输出音量" max={200} value={output.master} onInput={(v) => void setMasterVolume(v)} />
        </Row>
        <div class="st-mictest">
          <button
            class="st-btn"
            classList={{ active: micTest.on }}
            disabled={voiceActive()}
            aria-pressed={micTest.on}
            data-tip={voiceActive() ? "语音通话中无法测试" : undefined}
            onClick={() => void toggleMicTest()}
          >
            {micTest.on ? "停止测试" : "测试麦克风"}
          </button>
          <div class="st-meter" role="meter" aria-label="麦克风电平" aria-valuemin={0} aria-valuemax={100} aria-valuenow={micTest.level}>
            <div class="st-meter-fill" style={{ "clip-path": `inset(0 ${100 - micTest.level}% 0 0)` }} />
          </div>
        </div>
      </Section>

      <Section title="音频设置">
        <Row label="降噪" for="st-denoise">
          <Switch id="st-denoise" label="降噪" checked={denoise()} onChange={(v) => void setDenoise(v)} />
        </Row>
        <Row label="降噪模型" for="st-denoise-mode" desc={denoise() && denoiseMode() === "agora" && (agoraFallback() || (!session.me && !session.oopz)) ? "正在使用 RNNoise" : undefined}>
          <Select id="st-denoise-mode" label="降噪模型" value={denoiseMode()} onChange={(v) => void applyDenoise(denoise(), v as DenoiseMode)}>
            <For each={DENOISE_MODES}>{(m) => <option value={m.id}>{m.name}</option>}</For>
          </Select>
        </Row>
        <Row label="音效音量">
          <Slider label="音效音量" max={100} value={effects.volume} onInput={(v) => void setEffectVolume(v)} />
        </Row>
      </Section>
    </>
  );
}
