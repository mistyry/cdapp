import { Show, createEffect, createSignal, on, onCleanup, onMount } from "solid-js";
import { ChevronDown, ChevronLeft, CircleDot, Eye, EyeOff, Headphones } from "lucide-solid";
import { renderSVG } from "uqr";
import { api, errorKind, errorText, type QrStatus } from "../../lib/api";
import {
  enterWorkspace,
  loginKookComplete,
  logoutKook,
  logoutOopz,
  session,
  setOopzSession,
  setSession,
} from "../../stores/session";

type KookStatus = QrStatus["status"] | "loading" | "failed";
type ReturnTarget = "kook" | "oopz" | "enter";

const QR_OVERLAY: Record<Exclude<KookStatus, "waiting">, string> = {
  loading: "正在获取二维码",
  scanned: "已在手机扫码",
  confirmed: "登录中",
  unknown: "二维码已失效",
  failed: "获取二维码失败",
};

const QR_HINT: Partial<Record<KookStatus, string>> = {
  waiting: "使用 KOOK 手机端扫码登录",
  scanned: "在手机上确认登录",
};

const POLL_MS = 1000;
const QR_TTL_MS = 300_000;
const MAX_PASSWORD_BYTES = 190;
const COUNTRY_CODES = ["+86", "+852", "+853", "+886", "+1", "+81"] as const;
const utf8Encoder = new TextEncoder();

export default function Login() {
  const initialTarget = session.loginTarget;
  const [view, setView] = createSignal<"overview" | "focus">(initialTarget ? "focus" : "overview");
  const [focusTarget, setFocusTarget] = createSignal<"kook" | "oopz">(initialTarget ?? "kook");

  const [content, setContent] = createSignal("");
  const [kookStatus, setKookStatus] = createSignal<KookStatus>("loading");
  const [kookError, setKookError] = createSignal("");
  const [kookConfirming, setKookConfirming] = createSignal(false);

  const [oopzMode, setOopzMode] = createSignal<"sms" | "pwd">("sms");
  const [countryCode, setCountryCode] = createSignal("+86");
  const [phone, setPhone] = createSignal("");
  const [code, setCode] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [showPwd, setShowPwd] = createSignal(false);
  const [oopzError, setOopzError] = createSignal("");
  const [verifying, setVerifying] = createSignal(false);
  const [submitting, setSubmitting] = createSignal(false);
  const [entering, setEntering] = createSignal(false);
  const [countdown, setCountdown] = createSignal(0);
  const [sent, setSent] = createSignal(false);

  let mounted = true;
  let returnTarget: ReturnTarget = initialTarget ?? "kook";
  let kookLoginBtn: HTMLButtonElement | undefined;
  let kookLogoutBtn: HTMLButtonElement | undefined;
  let oopzLoginBtn: HTMLButtonElement | undefined;
  let oopzLogoutBtn: HTMLButtonElement | undefined;
  let backBtn: HTMLButtonElement | undefined;
  let enterBtn: HTMLButtonElement | undefined;
  let phoneInput: HTMLInputElement | undefined;
  let codeInput: HTMLInputElement | undefined;
  let pwdInput: HTMLInputElement | undefined;
  let smsTabBtn: HTMLButtonElement | undefined;
  let pwdTabBtn: HTMLButtonElement | undefined;
  let sendBtn: HTMLButtonElement | undefined;
  let submitBtn: HTMLButtonElement | undefined;

  let qrRun = 0;
  let oopzRun = 0;
  let countdownTimer: ReturnType<typeof setInterval> | undefined;
  const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
  const cancelQr = (qr: string) => qr && api.loginQrCancel(qr).catch(() => {});
  const focusBusy = () => verifying() || submitting() || kookConfirming();

  const focusOverviewTarget = (target: ReturnTarget) => {
    queueMicrotask(() => {
      if (!mounted || view() !== "overview") return;
      if (target === "enter" && enterBtn && !enterBtn.disabled) {
        enterBtn.focus();
        return;
      }
      if (target === "kook") {
        (kookLoginBtn ?? kookLogoutBtn ?? enterBtn)?.focus();
        return;
      }
      (oopzLoginBtn ?? oopzLogoutBtn ?? enterBtn)?.focus();
    });
  };

  const stopQr = () => {
    qrRun++;
    const qr = content();
    setContent("");
    if (qr && kookStatus() !== "confirmed") cancelQr(qr);
  };

  const startQr = async () => {
    const my = ++qrRun;
    const prev = content();
    setContent("");
    if (prev) cancelQr(prev);
    setKookError("");
    setKookStatus("loading");
    let qr: string;
    try {
      qr = await api.loginQrCode();
    } catch (e) {
      if (my === qrRun && mounted) {
        setKookStatus("failed");
        setKookError(`获取二维码失败：${errorText(e)}`);
      }
      return;
    }
    if (!mounted || my !== qrRun) return void cancelQr(qr);
    setContent(qr);
    setKookStatus("waiting");
    const deadline = Date.now() + QR_TTL_MS;
    let failures = 0;
    while (mounted && my === qrRun) {
      await sleep(POLL_MS);
      if (!mounted || my !== qrRun) return;
      if (Date.now() > deadline) {
        setContent("");
        cancelQr(qr);
        setKookStatus("unknown");
        return;
      }
      try {
        const poll = await api.loginQrPoll(qr);
        if (!mounted || my !== qrRun) return;
        const s = poll.status;
        if (s === "confirmed" && session.phase === "login") {
          qrRun++;
          setKookStatus("confirmed");
          setKookConfirming(true);
          const ok = await loginKookComplete(poll.me);
          if (mounted) setKookConfirming(false);
          if (!mounted || view() !== "focus" || focusTarget() !== "kook" || session.phase !== "login") return;
          if (ok) {
            setView("overview");
            setSession("loginTarget", null);
            focusOverviewTarget("enter");
          } else {
            setKookStatus("failed");
            setKookError(session.notice ?? "登录失败");
          }
          return;
        }
        failures = 0;
        setKookError("");
        setKookStatus(s);
        if (s === "unknown") return;
      } catch (e) {
        if (!mounted || my !== qrRun) return;
        setKookError(`查询扫码状态失败：${errorText(e)}`);
        if (++failures >= 5) {
          setKookStatus("failed");
          return;
        }
      }
    }
  };

  createEffect(
    on(
      () => view() === "focus" && focusTarget() === "kook" && !session.me,
      (active) => {
        if (active) void startQr();
        else stopQr();
      },
    ),
  );

  onMount(() => {
    if (view() === "focus") {
      (focusTarget() === "oopz" ? phoneInput : backBtn)?.focus();
    }
  });

  const openFocus = (target: "kook" | "oopz") => {
    if (entering()) return;
    returnTarget = target;
    setFocusTarget(target);
    setView("focus");
    setSession("loginTarget", target);
    queueMicrotask(() => {
      if (mounted && view() === "focus") (target === "oopz" ? phoneInput : backBtn)?.focus();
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
    oopzRun++;
    document.removeEventListener("keydown", onGlobalKey);
    clearInterval(countdownTimer);
    stopQr();
  });

  const validPhone = () => {
    const digits = phone().trim();
    if (!/^\d+$/.test(digits)) return false;
    return countryCode() === "+86" ? /^1\d{10}$/.test(digits) : digits.length >= 6 && digits.length <= 15;
  };

  const switchOopzMode = (mode: "sms" | "pwd") => {
    if (focusBusy()) return;
    setOopzMode(mode);
    setOopzError("");
  };

  const onTabKey = (e: KeyboardEvent) => {
    if (focusBusy()) return;
    let next: "sms" | "pwd" | undefined;
    if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
      next = oopzMode() === "sms" ? "pwd" : "sms";
    } else if (e.key === "Home") {
      next = "sms";
    } else if (e.key === "End") {
      next = "pwd";
    } else {
      return;
    }
    e.preventDefault();
    switchOopzMode(next);
    (next === "sms" ? smsTabBtn : pwdTabBtn)?.focus();
  };

  const startCountdown = () => {
    clearInterval(countdownTimer);
    setSent(true);
    setCountdown(60);
    countdownTimer = setInterval(() => {
      setCountdown((n) => {
        if (n <= 1) {
          clearInterval(countdownTimer);
          return 0;
        }
        return n - 1;
      });
    }, 1000);
  };

  const sendSmsCode = async () => {
    if (verifying() || submitting() || countdown() > 0) return;
    if (!validPhone()) {
      setOopzError("请输入正确手机号");
      phoneInput?.focus();
      return;
    }
    const my = ++oopzRun;
    let ok = false;
    setOopzError("");
    setVerifying(true);
    try {
      await api.oopzSendSms(phone().trim(), countryCode());
      if (!mounted || my !== oopzRun) return;
      ok = true;
      startCountdown();
      queueMicrotask(() => {
        if (mounted && view() === "focus" && oopzMode() === "sms") codeInput?.focus();
      });
    } catch (e) {
      if (!mounted || my !== oopzRun) return;
      if (errorKind(e) === "local" && errorText(e) === "已取消") {
        setOopzError("");
      } else {
        setOopzError(errorText(e));
      }
    } finally {
      if (mounted && my === oopzRun) {
        setVerifying(false);
        if (!ok) {
          queueMicrotask(() => {
            if (mounted && view() === "focus" && oopzMode() === "sms" && !sendBtn?.disabled) sendBtn?.focus();
          });
        }
      }
    }
  };

  const submitOopz = async (e: SubmitEvent) => {
    e.preventDefault();
    if (verifying() || submitting()) return;
    if (!validPhone()) {
      setOopzError("请输入正确手机号");
      phoneInput?.focus();
      return;
    }
    if (oopzMode() === "sms") {
      if (!/^\d{6}$/.test(code().trim())) {
        setOopzError("请输入 6 位验证码");
        codeInput?.focus();
        return;
      }
    } else if (!password()) {
      setOopzError("请输入密码");
      pwdInput?.focus();
      return;
    } else if (utf8Encoder.encode(password()).length > MAX_PASSWORD_BYTES) {
      setOopzError("密码长度不能超过 190 字节");
      pwdInput?.focus();
      return;
    }
    const my = ++oopzRun;
    setOopzError("");
    setSubmitting(true);
    try {
      const profile =
        oopzMode() === "sms"
          ? await api.oopzLoginSms(phone().trim(), countryCode(), code().trim())
          : await api.oopzLoginPassword(phone().trim(), countryCode(), password());
      if (!mounted || my !== oopzRun) return;
      setOopzSession(profile);
      setCode("");
      setPassword("");
      setView("overview");
      setSession("loginTarget", null);
      focusOverviewTarget("enter");
    } catch (err) {
      if (!mounted || my !== oopzRun) return;
      setOopzError(errorText(err));
    } finally {
      if (mounted && my === oopzRun) setSubmitting(false);
    }
  };

  const onEnterWorkspace = async () => {
    if (entering() || (!kookLogged() && !oopzLogged())) return;
    setEntering(true);
    try {
      await enterWorkspace();
    } finally {
      if (mounted) setEntering(false);
    }
  };

  const kookLogged = () => Boolean(session.me);
  const oopzLogged = () => Boolean(session.oopz);
  const kookDesc = () => (session.me ? session.me.name || "KOOK 账号" : session.notice || "扫码登录");
  const oopzDesc = () => {
    if (session.oopz) return session.oopz.name || (session.oopz.pid ? `ID ${session.oopz.pid}` : "OOPZ 账号");
    return session.oopzNotice || "手机登录";
  };
  const hubHint = () => {
    if (kookLogged() && oopzLogged()) return "已登录 KOOK 与 OOPZ";
    if (kookLogged()) return "已登录 KOOK";
    if (oopzLogged()) return "已登录 OOPZ";
    return "请至少登录一个平台";
  };
  const canRefresh = () => kookStatus() === "unknown" || kookStatus() === "failed" || Boolean(kookError());
  const sendBtnLabel = () => {
    if (verifying()) return "验证中";
    if (countdown() > 0) return `${countdown()} 秒`;
    return sent() ? "重新获取" : "获取验证码";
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
                fallback={
                  <div>
                    <div class="sub-tabs" role="tablist" aria-label="OOPZ 登录方式" onKeyDown={onTabKey}>
                      <button
                        ref={smsTabBtn}
                        id="oopz-tab-sms"
                        type="button"
                        class="sub-tab"
                        role="tab"
                        aria-controls="oopz-panel"
                        aria-selected={oopzMode() === "sms"}
                        tabIndex={oopzMode() === "sms" ? 0 : -1}
                        disabled={focusBusy()}
                        onClick={() => switchOopzMode("sms")}
                      >
                        验证码登录
                      </button>
                      <button
                        ref={pwdTabBtn}
                        id="oopz-tab-pwd"
                        type="button"
                        class="sub-tab"
                        role="tab"
                        aria-controls="oopz-panel"
                        aria-selected={oopzMode() === "pwd"}
                        tabIndex={oopzMode() === "pwd" ? 0 : -1}
                        disabled={focusBusy()}
                        onClick={() => switchOopzMode("pwd")}
                      >
                        密码登录
                      </button>
                    </div>
                    <form
                      id="oopz-panel"
                      class="oopz-form"
                      role="tabpanel"
                      aria-labelledby={oopzMode() === "sms" ? "oopz-tab-sms" : "oopz-tab-pwd"}
                      onSubmit={submitOopz}
                      noValidate
                    >
                      <div>
                        <label class="field-label" for="oopz-phone">手机号</label>
                        <div class="phone-group">
                          <div class="select-wrap">
                            <select
                              id="oopz-cc"
                              aria-label="国家区号"
                              value={countryCode()}
                              onChange={(e) => setCountryCode(e.currentTarget.value)}
                            >
                              {COUNTRY_CODES.map((cc) => (
                                <option value={cc}>{cc}</option>
                              ))}
                            </select>
                            <ChevronDown size={16} aria-hidden="true" />
                          </div>
                          <input
                            ref={phoneInput}
                            id="oopz-phone"
                            class="text-input"
                            type="tel"
                            inputMode="numeric"
                            autocomplete="tel"
                            maxLength={15}
                            placeholder="请输入手机号"
                            value={phone()}
                            onInput={(e) => setPhone(e.currentTarget.value)}
                          />
                        </div>
                      </div>

                      <Show
                        when={oopzMode() === "sms"}
                        fallback={
                          <div>
                            <label class="field-label" for="oopz-password">密码</label>
                            <div class="pw-wrap">
                              <input
                                ref={pwdInput}
                                id="oopz-password"
                                class="text-input"
                                type={showPwd() ? "text" : "password"}
                                autocomplete="current-password"
                                placeholder="请输入密码"
                                value={password()}
                                onInput={(e) => setPassword(e.currentTarget.value)}
                              />
                              <button
                                type="button"
                                class="pw-toggle"
                                aria-label={showPwd() ? "隐藏密码" : "显示密码"}
                                aria-pressed={showPwd()}
                                onClick={() => setShowPwd((v) => !v)}
                              >
                                {showPwd() ? <Eye size={16} aria-hidden="true" /> : <EyeOff size={16} aria-hidden="true" />}
                              </button>
                            </div>
                          </div>
                        }
                      >
                        <div>
                          <label class="field-label" for="oopz-code">验证码</label>
                          <div class="input-row">
                            <input
                              ref={codeInput}
                              id="oopz-code"
                              class="text-input"
                              type="text"
                              inputMode="numeric"
                              maxLength={6}
                              autocomplete="one-time-code"
                              placeholder="6 位验证码"
                              value={code()}
                              onInput={(e) => setCode(e.currentTarget.value)}
                            />
                            <button
                              ref={sendBtn}
                              type="button"
                              class="code-btn"
                              disabled={countdown() > 0}
                              aria-disabled={verifying() || submitting() || countdown() > 0}
                              onClick={() => void sendSmsCode()}
                            >
                              {sendBtnLabel()}
                            </button>
                          </div>
                        </div>
                      </Show>

                      <p class="form-error" role="alert">{oopzError()}</p>
                      <button ref={submitBtn} class="btn-primary full-btn" type="submit" aria-disabled={verifying() || submitting()}>
                        {submitting() ? "登录中" : "登录"}
                      </button>
                    </form>
                  </div>
                }
              >
                <div class="qr-pane">
                  <div class="qr-box">
                    <div
                      class="qr-svg"
                      innerHTML={content() && kookStatus() !== "unknown" ? renderSVG(content(), { border: 2 }) : ""}
                    />
                    <Show when={kookStatus() !== "waiting"}>
                      <div class="qr-overlay" role={kookStatus() === "failed" ? undefined : "status"}>
                        <Show when={kookStatus() === "loading" || kookStatus() === "confirmed"}>
                          <div class="qr-spinner" />
                        </Show>
                        <span class="status-text">{QR_OVERLAY[kookStatus() as Exclude<KookStatus, "waiting">]}</span>
                      </div>
                    </Show>
                  </div>
                  <Show when={QR_HINT[kookStatus()]}>
                    {(hint) => (
                      <p class={`status-text ${kookStatus() === "scanned" ? "ok" : ""}`} role="status">
                        {hint()}
                      </p>
                    )}
                  </Show>
                  <Show when={kookError()}>
                    <p class="error-text" role="alert">{kookError()}</p>
                  </Show>
                  <Show when={canRefresh()}>
                    <button type="button" class="btn-primary qr-retry" disabled={kookConfirming()} onClick={() => void startQr()}>
                      刷新二维码
                    </button>
                  </Show>
                </div>
              </Show>
            </div>
          }
        >
          <div>
            <div class="brand-head">
              <img src="/icon.svg" alt="" width={56} height={56} draggable={false} />
              <h1>登录 cdapp</h1>
              <p>非官方 KOOK 与 OOPZ 客户端</p>
            </div>

            <div class="hub-card-list">
              <div class="hub-row">
                <div class={`row-icon ${kookLogged() ? "on" : ""}`} aria-hidden="true">
                  <Headphones size={18} />
                </div>
                <div class="hub-row-text">
                  <span class="hub-row-label">KOOK</span>
                  <div class={`hub-row-desc ${!kookLogged() && session.notice ? "warn" : ""}`}>{kookDesc()}</div>
                </div>
                <div class="hub-row-ctl">
                  <Show
                    when={kookLogged()}
                    fallback={
                      <button
                        ref={kookLoginBtn}
                        type="button"
                        class="hub-btn brand"
                        disabled={entering()}
                        onClick={() => openFocus("kook")}
                      >
                        登录
                      </button>
                    }
                  >
                    <span class="state-tag">已登录</span>
                    <button
                      ref={kookLogoutBtn}
                      type="button"
                      class="hub-btn danger"
                      disabled={entering()}
                      onClick={() => {
                        void logoutKook();
                        queueMicrotask(() => {
                          if (mounted && view() === "overview") kookLoginBtn?.focus();
                        });
                      }}
                    >
                      退出
                    </button>
                  </Show>
                </div>
              </div>

              <div class="hub-divider" />

              <div class="hub-row">
                <div class={`row-icon ${oopzLogged() ? "on" : ""}`} aria-hidden="true">
                  <CircleDot size={18} />
                </div>
                <div class="hub-row-text">
                  <span class="hub-row-label">OOPZ</span>
                  <div class={`hub-row-desc ${!oopzLogged() && session.oopzNotice ? "warn" : ""}`}>
                    {oopzDesc()}
                  </div>
                </div>
                <div class="hub-row-ctl">
                  <Show
                    when={oopzLogged()}
                    fallback={
                      <button
                        ref={oopzLoginBtn}
                        type="button"
                        class="hub-btn brand"
                        disabled={entering()}
                        onClick={() => openFocus("oopz")}
                      >
                        登录
                      </button>
                    }
                  >
                    <span class="state-tag">已登录</span>
                    <button
                      ref={oopzLogoutBtn}
                      type="button"
                      class="hub-btn danger"
                      disabled={entering()}
                      onClick={() => {
                        void logoutOopz();
                        queueMicrotask(() => {
                          if (mounted && view() === "overview") oopzLoginBtn?.focus();
                        });
                      }}
                    >
                      退出
                    </button>
                  </Show>
                </div>
              </div>
            </div>

            <div class="hub-footer">
              <p class="hub-hint" role="status">{hubHint()}</p>
              <button
                ref={enterBtn}
                type="button"
                class="btn-primary full-btn"
                disabled={!kookLogged() && !oopzLogged()}
                aria-disabled={(!kookLogged() && !oopzLogged()) || entering()}
                onClick={() => void onEnterWorkspace()}
              >
                {entering() ? "进入中" : "进入 cdapp"}
              </button>
            </div>
          </div>
        </Show>
      </section>
    </main>
  );
}
