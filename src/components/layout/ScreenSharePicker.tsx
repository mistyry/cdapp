import { For, Show, createResource, createSignal, onCleanup } from "solid-js";
import Check from "lucide-solid/icons/check";
import Monitor from "lucide-solid/icons/monitor";
import X from "lucide-solid/icons/x";
import type { ShareSource } from "../../lib/api";
import { api } from "../../lib/api";
import { defaultTierFor, frameRatesFor, loadSources, resolutionsFor, setShareAudio, share, shareAudio, sharing, startShare, updateShare } from "../../stores/share";
import { closeUserCard } from "../../stores/userCard";
import { voicePlatform } from "../../stores/voice";

type Tab = "screen" | "window";

const [open, setOpen] = createSignal(false);
export const openSharePicker = () => {
  closeUserCard(false);
  setOpen(true);
};

function Thumb(props: { source: ShareSource }) {
  const [src] = createResource(() => api.shareThumbnail(props.source.kind, props.source.id).catch(() => null));
  return (
    <span class="share-thumb">
      <Show when={src()} fallback={<Monitor size={28} />}>
        {(url) => <img src={url()} alt="" draggable={false} />}
      </Show>
    </span>
  );
}

const label = (s: ShareSource) => (s.kind === "screen" ? screenName(s) : s.name || s.application);
function screenName(s: ShareSource) {
  return `屏幕 ${s.name.replace(/^\\\\\.\\DISPLAY/, "")}`;
}

export default function ScreenSharePicker() {
  const Dialog = () => {
    const live = sharing();
    const [sources] = createResource(() =>
      live ? Promise.resolve([] as ShareSource[]) : api.sharePreviewOpen().catch(() => {}).then(loadSources),
    );
    if (!live) onCleanup(() => void api.sharePreviewClose().catch(() => {}));
    const plat = () => voicePlatform();
    const tier0 = defaultTierFor(plat());
    const [tab, setTab] = createSignal<Tab>("screen");
    const [picked, setPicked] = createSignal<Record<Tab, string | null>>({ screen: null, window: null });
    const [step, setStep] = createSignal<"source" | "quality">(live ? "quality" : "source");
    const [res, setRes] = createSignal(live ? share.resolution : tier0.resolution);
    const [fps, setFps] = createSignal(live ? share.frameRate : tier0.frameRate);
    const list = () => (sources() ?? []).filter((s) => s.kind === tab());
    const chosen = (t: Tab) => {
      const id = picked()[t];
      const all = (sources() ?? []).filter((s) => s.kind === t);
      return all.find((s) => s.id === id) ?? (t === "screen" ? all[0] : undefined);
    };
    const options = (name: string, opts: { v: number; name: string }[], get: () => number, set: (v: number) => void) => (
      <div class="share-field">
        <div class="share-label">{name}</div>
        <div class="share-opts" role="radiogroup" aria-label={name}>
          <For each={opts}>
            {(o) => (
              <button class="share-opt" role="radio" aria-checked={get() === o.v} onClick={() => set(o.v)}>
                <span class="audio-radio" />{o.name}
              </button>
            )}
          </For>
        </div>
      </div>
    );
    const close = () => setOpen(false);
    const confirm = () => {
      if (live) {
        void updateShare(res(), fps());
      } else {
        const s = chosen(tab());
        if (s) void startShare(s, res(), fps(), shareAudio[tab()]);
      }
      close();
    };
    const back = document.activeElement as HTMLElement | null;
    onCleanup(() => back?.isConnected && back.focus());
    let box!: HTMLDivElement;
    const trap = (e: KeyboardEvent) => {
      if (e.key === "Escape") return close();
      if (e.key !== "Tab") return;
      const items = [...box.querySelectorAll<HTMLElement>("input, button:not(:disabled)")];
      const first = items[0];
      const last = items[items.length - 1];
      if (e.shiftKey && document.activeElement === first) (e.preventDefault(), last?.focus());
      else if (!e.shiftKey && document.activeElement === last) (e.preventDefault(), first?.focus());
    };
    const tabBtn = (t: Tab, name: string) => (
      <button class="share-tab" role="tab" aria-selected={tab() === t} onClick={() => setTab(t)}>{name}</button>
    );
    return (
      <div class="dialog-mask" onClick={(e) => e.target === e.currentTarget && close()}>
        <div class="dialog share-dialog" ref={box} role="dialog" aria-modal="true" aria-labelledby="share-title" onKeyDown={trap}>
          <div class="share-head">
            <h3 id="share-title">{live ? "共享画质" : "屏幕共享"}</h3>
            <button class="icon-btn" data-tip="关闭" aria-label="关闭" onClick={close}><X size={20} /></button>
          </div>
          <Show when={step() === "source"} fallback={
            <div class="share-quality">
              {options("分辨率", resolutionsFor(plat()), res, setRes)}
              {options("帧率", frameRatesFor(plat()), fps, setFps)}
            </div>
          }>
            <div class="share-tabs" role="tablist">
              {tabBtn("screen", "屏幕")}
              {tabBtn("window", "窗口")}
            </div>
            <Show when={!sources.loading} fallback={<div class="share-empty">正在读取</div>}>
              <Show when={!sources.error} fallback={<div class="share-empty">无法读取可共享的内容</div>}>
                <Show when={list().length} fallback={<div class="share-empty">{tab() === "screen" ? "没有可共享的屏幕" : "没有可共享的窗口"}</div>}>
                  <div class="share-grid" role="listbox" aria-label={tab() === "screen" ? "屏幕" : "窗口"}>
                    <For each={list()}>
                      {(s) => (
                        <button class="share-item" role="option" aria-selected={chosen(tab())?.id === s.id}
                          aria-description={s.kind === "screen" && s.primary ? "主屏幕" : undefined}
                          onClick={() => setPicked((p) => ({ ...p, [tab()]: s.id }))}>
                          <Thumb source={s} />
                          <span class="share-name">{label(s)}</span>
                        </button>
                      )}
                    </For>
                  </div>
                </Show>
              </Show>
            </Show>
          </Show>
          <div class="share-foot">
            <Show when={step() === "source"} fallback={<span />}>
              <button class="share-check" role="checkbox" aria-checked={shareAudio[tab()]}
                onClick={() => setShareAudio(tab(), !shareAudio[tab()])}>
                <span class="check-box" classList={{ on: shareAudio[tab()] }}>
                  <Show when={shareAudio[tab()]}><Check size={12} stroke-width={3} /></Show>
                </span>
                {tab() === "screen" ? "分享系统声音" : "分享程序声音"}
              </button>
            </Show>
            <div class="dialog-actions">
              <Show when={step() === "source"} fallback={
                <>
                  <button class="dialog-cancel" onClick={() => (live ? close() : setStep("source"))}>{live ? "取消" : "上一步"}</button>
                  <button class="dialog-primary" disabled={live && share.updating} onClick={confirm}>{live ? "应用" : "开始共享"}</button>
                </>
              }>
                <button class="dialog-cancel" onClick={close}>取消</button>
                <button class="dialog-primary" disabled={!chosen(tab())} onClick={() => setStep("quality")}>下一步</button>
              </Show>
            </div>
          </div>
        </div>
      </div>
    );
  };
  return <Show when={open()}><Dialog /></Show>;
}
