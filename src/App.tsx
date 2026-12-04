import { Match, Show, Switch, createEffect, on, onCleanup, onMount, untrack } from "solid-js";
import { DM_VIEW, ui } from "./stores/ui";
import { boot, diag, pwPrompt, readCurrent, refreshAccess, session, setSession, skipRestore } from "./stores/session";
import GuildBar from "./components/layout/GuildBar";
import ChannelSidebar from "./components/layout/ChannelSidebar";
import ChatPane from "./components/layout/ChatPane";
import MemberPane from "./components/layout/MemberPane";
import MembersSlot from "./components/layout/MembersSlot";
import VoiceStage, { stageShown } from "./components/layout/VoiceStage";
import Collapse from "./components/common/Collapse";
import Login from "./components/auth/Login";
import Settings from "./components/settings/Settings";
import PasswordPrompt from "./components/layout/PasswordPrompt";
import ScreenSharePicker from "./components/layout/ScreenSharePicker";
import ScreenView from "./components/layout/ScreenView";
import { watch, watching } from "./stores/watch";
import ConnectionBar from "./components/common/ConnectionBar";
import { TipLayer } from "./components/common/Tip";
import { checkPtt, loadAudioPrefs } from "./stores/voice";
import { installHotkeyGuard, loadHotkeys } from "./stores/hotkey";
import { loadStorage, storage } from "./stores/storage";
import StorageProblem from "./components/common/StorageProblem";
import { dragRegion, titleInset, watchWindow } from "./stores/window";
import WindowControls from "./components/common/WindowControls";
import BootLoader from "./components/common/BootLoader";
import UserCard from "./components/common/UserCard";
import { closeUserCard } from "./stores/userCard";
import MediaViewer from "./components/media/MediaViewer";
import { soundsPending, syncSounds } from "./stores/sounds";
import { viewer } from "./stores/mediaViewer";
import { isWindows } from "./lib/platform";
import "./styles/theme.css";
import "./styles/layout.css";

export default function App() {
  onMount(() => {
    void loadStorage().then((info) => {
      if (info?.status !== "ready") return;
      void loadAudioPrefs();
      void loadHotkeys();
      void syncSounds();
      void boot();
    });
  });
  const unwatch = watchWindow();
  onCleanup(() => void unwatch.then((f) => f(), () => {}));
  onCleanup(installHotkeyGuard());
  const back = (e?: Event) => {
    void checkPtt();
    if (e?.type === "visibilitychange") diag(`窗口${document.hidden ? "隐藏" : "可见"}`);
    readCurrent();
    if (session.phase === "ready" && ui.view && session.access[ui.view]) void refreshAccess(ui.view);
  };
  window.addEventListener("focus", back);
  window.addEventListener("blur", back);
  document.addEventListener("visibilitychange", back);
  onCleanup(() => {
    window.removeEventListener("focus", back);
    window.removeEventListener("blur", back);
    document.removeEventListener("visibilitychange", back);
  });
  createEffect(on(() => ui.settings, (v) => !v && readCurrent(), { defer: true }));
  createEffect(() => {
    if (
      ui.settings ||
      viewer.open ||
      Boolean(pwPrompt.channelId) ||
      (watching() && (watch.mode === "app" || watch.mode === "screen"))
    ) {
      untrack(() => closeUserCard(false));
    }
  });
  return (
    <div class={`app ${titleInset() ? "titled" : ""} ${session.phase === "boot" && storage.info?.status !== "ready" && storage.info ? "" : session.phase === "boot" || soundsPending() ? "booting" : ""}`}>
      <Show when={titleInset()}>
        <div class="titlebar">
          <Show when={!(storage.info && storage.info.status !== "ready") && session.phase !== "boot" && !soundsPending()}>
            <img src="/icon.svg" alt="" width={20} height={20} draggable={false} />
            <span>cdapp</span>
          </Show>
        </div>
      </Show>
      <TipLayer />
      <Switch>
        <Match when={storage.info && storage.info.status !== "ready"}><div class="boot"><StorageProblem /></div></Match>
        <Match when={session.phase === "boot" || soundsPending()}><div class="boot"><BootLoader /></div></Match>
        <Match when={session.phase === "restore_failed"}>
          <div class="boot">
            <p>无法连接到服务器</p>
            <p>登录信息已保留</p>
            <div>
              <button class="login-retry" onClick={boot}>重试</button>
              <button class="login-alt" onClick={skipRestore}>前往登录</button>
            </div>
          </div>
        </Match>
        <Match when={session.phase === "login"}><Login /></Match>
        <Match when={session.phase === "ready"}>
          <GuildBar />
          <div class="shell">
            <Show when={session.me || session.oopz}><ConnectionBar /></Show>
            <ChannelSidebar />
            <div class="stage-col">
              <Collapse class="stage-slot" innerClass="stage-slot-inner" open={Boolean(session.me || session.oopz) && stageShown()} trackHeight>
                <VoiceStage />
              </Collapse>
              <div class="stage-row">
                <ChatPane />
                <MembersSlot open={ui.view !== DM_VIEW && ui.showMembers}>
                  <MemberPane />
                </MembersSlot>
              </div>
            </div>
          </div>
          <Show when={ui.settings}><Settings /></Show>
          <Show when={session.me || session.oopz}>
            <PasswordPrompt />
            <ScreenSharePicker />
            <Show when={watching() && (watch.mode === "app" || watch.mode === "screen")}>
              <div class="screen-overlay"><ScreenView /></div>
            </Show>
          </Show>
        </Match>
      </Switch>
      <Show when={session.phase === "ready" && viewer.open}><MediaViewer /></Show>
      <Show when={session.phase === "ready"}><UserCard /></Show>
      <Show when={session.error}>
        <div class="toast" onClick={() => setSession("error", null)}>{session.error}</div>
      </Show>
      <Show when={titleInset()}><div class="title-drag" data-tauri-drag-region={dragRegion()} /></Show>
      <Show when={isWindows && titleInset()}><WindowControls /></Show>
    </div>
  );
}
