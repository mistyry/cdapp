import { Show, createSignal } from "solid-js";
import ChevronDown from "lucide-solid/icons/chevron-down";
import Eye from "lucide-solid/icons/eye";
import EyeOff from "lucide-solid/icons/eye-off";
import { api, errorKind, errorText } from "../../lib/api";
import { setOopzSession } from "../../stores/session";

const MAX_PASSWORD_BYTES = 190;
const COUNTRY_CODES = ["+86", "+852", "+853", "+886", "+1", "+81"] as const;
const utf8Encoder = new TextEncoder();

export function createOopzCtrl(opts: {
  isMounted: () => boolean;
  isActive: () => boolean;
  isFocusBusy: () => boolean;
  onSuccess: () => void;
}) {
  const [oopzMode, setOopzMode] = createSignal<"sms" | "pwd">("sms");
  const [countryCode, setCountryCode] = createSignal("+86");
  const [phone, setPhone] = createSignal("");
  const [code, setCode] = createSignal("");
  const [password, setPassword] = createSignal("");
  const [showPwd, setShowPwd] = createSignal(false);
  const [oopzError, setOopzError] = createSignal("");
  const [verifying, setVerifying] = createSignal(false);
  const [submitting, setSubmitting] = createSignal(false);
  const [countdown, setCountdown] = createSignal(0);
  const [sent, setSent] = createSignal(false);

  let phoneInput: HTMLInputElement | undefined;
  let codeInput: HTMLInputElement | undefined;
  let pwdInput: HTMLInputElement | undefined;
  let smsTabBtn: HTMLButtonElement | undefined;
  let pwdTabBtn: HTMLButtonElement | undefined;
  let sendBtn: HTMLButtonElement | undefined;
  let submitBtn: HTMLButtonElement | undefined;

  let oopzRun = 0;
  let countdownTimer: ReturnType<typeof setInterval> | undefined;

  const validPhone = () => {
    const digits = phone().trim();
    if (!/^\d+$/.test(digits)) return false;
    return countryCode() === "+86" ? /^1\d{10}$/.test(digits) : digits.length >= 6 && digits.length <= 15;
  };

  const switchOopzMode = (mode: "sms" | "pwd") => {
    if (opts.isFocusBusy()) return;
    setOopzMode(mode);
    setOopzError("");
  };

  const onTabKey = (e: KeyboardEvent) => {
    if (opts.isFocusBusy()) return;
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
      if (!opts.isMounted() || my !== oopzRun) return;
      ok = true;
      startCountdown();
      queueMicrotask(() => {
        if (opts.isMounted() && opts.isActive() && oopzMode() === "sms") codeInput?.focus();
      });
    } catch (e) {
      if (!opts.isMounted() || my !== oopzRun) return;
      if (errorKind(e) === "local" && errorText(e) === "已取消") {
        setOopzError("");
      } else {
        setOopzError(errorText(e));
      }
    } finally {
      if (opts.isMounted() && my === oopzRun) {
        setVerifying(false);
        if (!ok) {
          queueMicrotask(() => {
            if (opts.isMounted() && opts.isActive() && oopzMode() === "sms" && !sendBtn?.disabled) sendBtn?.focus();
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
      if (!opts.isMounted() || my !== oopzRun) return;
      setOopzSession(profile);
      setCode("");
      setPassword("");
      opts.onSuccess();
    } catch (err) {
      if (!opts.isMounted() || my !== oopzRun) return;
      setOopzError(errorText(err));
    } finally {
      if (opts.isMounted() && my === oopzRun) setSubmitting(false);
    }
  };

  const sendBtnLabel = () => {
    if (verifying()) return "验证中";
    if (countdown() > 0) return `${countdown()} 秒`;
    return sent() ? "重新获取" : "获取验证码";
  };

  return {
    oopzMode,
    countryCode,
    setCountryCode,
    phone,
    setPhone,
    code,
    setCode,
    password,
    setPassword,
    showPwd,
    setShowPwd,
    oopzError,
    verifying,
    submitting,
    countdown,
    busy: () => verifying() || submitting(),
    focusPhone: () => phoneInput?.focus(),
    setRefs: {
      phone: (el: HTMLInputElement | undefined) => { phoneInput = el; },
      code: (el: HTMLInputElement | undefined) => { codeInput = el; },
      pwd: (el: HTMLInputElement | undefined) => { pwdInput = el; },
      smsTab: (el: HTMLButtonElement | undefined) => { smsTabBtn = el; },
      pwdTab: (el: HTMLButtonElement | undefined) => { pwdTabBtn = el; },
      send: (el: HTMLButtonElement | undefined) => { sendBtn = el; },
      submit: (el: HTMLButtonElement | undefined) => { submitBtn = el; },
    },
    switchOopzMode,
    onTabKey,
    sendSmsCode,
    submitOopz,
    sendBtnLabel,
    dispose: () => {
      oopzRun++;
      clearInterval(countdownTimer);
    },
    isFocusBusy: opts.isFocusBusy,
    getSubmitBtn: () => submitBtn,
  };
}

export type OopzCtrl = ReturnType<typeof createOopzCtrl>;

export default function OopzLogin(p: { ctrl: OopzCtrl }) {
  const c = p.ctrl;
  return (
    <div>
      <div class="sub-tabs" role="tablist" aria-label="OOPZ 登录方式" onKeyDown={c.onTabKey}>
        <button
          ref={c.setRefs.smsTab}
          id="oopz-tab-sms"
          type="button"
          class="sub-tab"
          role="tab"
          aria-controls="oopz-panel"
          aria-selected={c.oopzMode() === "sms"}
          tabIndex={c.oopzMode() === "sms" ? 0 : -1}
          disabled={c.isFocusBusy()}
          onClick={() => c.switchOopzMode("sms")}
        >
          验证码登录
        </button>
        <button
          ref={c.setRefs.pwdTab}
          id="oopz-tab-pwd"
          type="button"
          class="sub-tab"
          role="tab"
          aria-controls="oopz-panel"
          aria-selected={c.oopzMode() === "pwd"}
          tabIndex={c.oopzMode() === "pwd" ? 0 : -1}
          disabled={c.isFocusBusy()}
          onClick={() => c.switchOopzMode("pwd")}
        >
          密码登录
        </button>
      </div>
      <form
        id="oopz-panel"
        class="oopz-form"
        role="tabpanel"
        aria-labelledby={c.oopzMode() === "sms" ? "oopz-tab-sms" : "oopz-tab-pwd"}
        onSubmit={c.submitOopz}
        noValidate
      >
        <div>
          <label class="field-label" for="oopz-phone">手机号</label>
          <div class="phone-group">
            <div class="select-wrap">
              <select
                id="oopz-cc"
                aria-label="国家区号"
                value={c.countryCode()}
                onChange={(e) => c.setCountryCode(e.currentTarget.value)}
              >
                {COUNTRY_CODES.map((cc) => (
                  <option value={cc}>{cc}</option>
                ))}
              </select>
              <ChevronDown size={16} aria-hidden="true" />
            </div>
            <input
              ref={c.setRefs.phone}
              id="oopz-phone"
              class="text-input"
              type="tel"
              inputMode="numeric"
              autocomplete="tel"
              maxLength={15}
              placeholder="请输入手机号"
              value={c.phone()}
              onInput={(e) => c.setPhone(e.currentTarget.value)}
            />
          </div>
        </div>

        <Show
          when={c.oopzMode() === "sms"}
          fallback={
            <div>
              <label class="field-label" for="oopz-password">密码</label>
              <div class="pw-wrap">
                <input
                  ref={c.setRefs.pwd}
                  id="oopz-password"
                  class="text-input"
                  type={c.showPwd() ? "text" : "password"}
                  autocomplete="current-password"
                  placeholder="请输入密码"
                  value={c.password()}
                  onInput={(e) => c.setPassword(e.currentTarget.value)}
                />
                <button
                  type="button"
                  class="pw-toggle"
                  aria-label={c.showPwd() ? "隐藏密码" : "显示密码"}
                  aria-pressed={c.showPwd()}
                  onClick={() => c.setShowPwd((v) => !v)}
                >
                  {c.showPwd() ? <Eye size={16} aria-hidden="true" /> : <EyeOff size={16} aria-hidden="true" />}
                </button>
              </div>
            </div>
          }
        >
          <div>
            <label class="field-label" for="oopz-code">验证码</label>
            <div class="input-row">
              <input
                ref={c.setRefs.code}
                id="oopz-code"
                class="text-input"
                type="text"
                inputMode="numeric"
                maxLength={6}
                autocomplete="one-time-code"
                placeholder="6 位验证码"
                value={c.code()}
                onInput={(e) => c.setCode(e.currentTarget.value)}
              />
              <button
                ref={c.setRefs.send}
                type="button"
                class="code-btn"
                disabled={c.countdown() > 0}
                aria-disabled={c.verifying() || c.submitting() || c.countdown() > 0}
                onClick={() => void c.sendSmsCode()}
              >
                {c.sendBtnLabel()}
              </button>
            </div>
          </div>
        </Show>

        <p class="form-error" role="alert">{c.oopzError()}</p>
        <button ref={c.setRefs.submit} class="btn-primary full-btn" type="submit" aria-disabled={c.verifying() || c.submitting()}>
          {c.submitting() ? "登录中" : "登录"}
        </button>
      </form>
    </div>
  );
}
