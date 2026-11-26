import { Show, createSignal, onCleanup, onMount } from "solid-js";
import ChevronLeft from "lucide-solid/icons/chevron-left";
import { enterWorkspace, session, setSession } from "../../stores/session";
import LoginOverview, { type OverviewRefs } from "./LoginOverview";
import OopzLogin, { createOopzCtrl } from "./OopzLogin";
import QrLogin from "./QrLogin";

type ReturnTarget = "kook" | "oopz" | "enter";

export default function Login() {
  const initialTarget = session.loginTarget;
  const [view, setView] = createSignal<"overview" | "focus">(initialTarget ? "focus" : "overview");
  const [focusTarget, setFocusTarget] = createSignal<"kook" | "oopz">(initialTarget ?? "kook");
  const [kookConfirming, setKookConfirming] = createSignal(false);
  const [entering, setEntering] = createSignal(false);

  let mounted = true;
  let returnTarget: ReturnTarget = initialTarget ?? "kook";
  const overviewRefs: OverviewRefs = {};
  let backBtn: HTMLButtonElement | undefined;

  const live = (el?: HTMLButtonElement) => (el?.isConnected ? el : undefined);

  const focusOverviewTarget = (target: ReturnTarget) => {
    queueMicrotask(() => {
      if (!mounted || view() !== "overview") return;
      const enterEl = live(overviewRefs.enter);
      if (target === "enter" && enterEl && !enterEl.disabled) {
        enterEl.focus();
        return;
      }
      if (target === "kook") {
        (live(overviewRefs.kookLogin) ?? live(overviewRefs.kookLogout) ?? enterEl)?.focus();
        return;
      }
      (live(overviewRefs.oopzLogin) ?? live(overviewRefs.oopzLogout) ?? enterEl)?.focus();
    });
  };

  const focusBusy = () => oopz.busy() || kookConfirming();

  const onPlatformSuccess = () => {
    setView("overview");
    setSession("loginTarget", null);
    focusOverviewTarget("enter");
  };

  const oopz = createOopzCtrl({
    isMounted: () => mounted,
    isActive: () => view() === "focus",
    isFocusBusy: focusBusy,
    onSuccess: onPlatformSuccess,
  });

  onMount(() => {
    if (view() === "focus") {
      if (focusTarget() === "oopz") oopz.focusPhone();
      else backBtn?.focus();
    }
  });

  const openFocus = (target: "kook" | "oopz") => {
    if (entering()) return;
    returnTarget = target;
    setFocusTarget(target);
    setView("focus");
    setSession("loginTarget", target);
    queueMicrotask(() => {
      if (!mounted || view() !== "focus") return;
      if (target === "oopz") oopz.focusPhone();
      else backBtn?.focus();
    });
  };

  const backOverview = (restoreFocus: boolean) => {
    if (focusBusy()) return;
    setView("overview");
    setSession("loginTarget", null);
    if (restoreFocus) focusOverviewTarget(returnTarget);
  };

  const onGlobalKey = (e: KeyboardEvent) => {
    if (e.key === "Escape" && view() === "focus" && !focusBusy()) {
      e.preventDefault();
      backOverview(true);
    }
  };
  document.addEventListener("keydown", onGlobalKey);
  onCleanup(() => {
    mounted = false;
    oopz.dispose();
    document.removeEventListener("keydown", onGlobalKey);
  });

  const onEnterWorkspace = async () => {
    if (entering() || (!session.me && !session.oopz)) return;
    setEntering(true);
    try {
      await enterWorkspace();
    } finally {
      if (mounted) setEntering(false);
    }
  };

  const onLogoutFocus = (target: "kook" | "oopz") => {
    queueMicrotask(() => {
      if (!mounted || view() !== "overview") return;
      if (target === "kook") live(overviewRefs.kookLogin)?.focus();
      else live(overviewRefs.oopzLogin)?.focus();
    });
  };

  return (
    <main class="login-stage">
      <section class="hub-card" aria-label="登录 cdapp">
        <Show
          when={view() === "overview"}
          fallback={
            <div>
              <div class="focus-head">
                <button
                  ref={backBtn}
                  type="button"
                  class="back-btn"
                  aria-label="返回"
                  disabled={focusBusy()}
                  onClick={() => backOverview(true)}
                >
                  <ChevronLeft size={16} aria-hidden="true" />
                  <span>返回</span>
                </button>
                <div class="focus-title">{focusTarget() === "kook" ? "登录 KOOK" : "登录 OOPZ"}</div>
                <kbd class="focus-esc">Esc</kbd>
              </div>

              <Show
                when={focusTarget() === "kook"}
                fallback={<OopzLogin ctrl={oopz} />}
              >
                <QrLogin
                  active={() => view() === "focus" && focusTarget() === "kook"}
                  onConfirming={setKookConfirming}
                  onSuccess={onPlatformSuccess}
                />
              </Show>
            </div>
          }
        >
          <LoginOverview
            refs={overviewRefs}
            entering={entering}
            onOpenFocus={openFocus}
            onEnter={() => void onEnterWorkspace()}
            onLogoutFocus={onLogoutFocus}
          />
        </Show>
      </section>
    </main>
  );
}
