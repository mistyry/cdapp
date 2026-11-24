import { Show, createEffect, createSignal, on, onCleanup } from "solid-js";
import { renderSVG } from "uqr";
import { api, errorText, type QrStatus } from "../../lib/api";
import { loginKookComplete, session } from "../../stores/session";

type KookStatus = QrStatus["status"] | "loading" | "failed";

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
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
const cancelQr = (qr: string) => qr && api.loginQrCancel(qr).catch(() => {});

export default function QrLogin(p: {
  active: () => boolean;
  onConfirming: (busy: boolean) => void;
  onSuccess: () => void;
}) {
  const [content, setContent] = createSignal("");
  const [kookStatus, setKookStatus] = createSignal<KookStatus>("loading");
  const [kookError, setKookError] = createSignal("");
  const [kookConfirming, setKookConfirming] = createSignal(false);

  let mounted = true;
  let qrRun = 0;

  const setConfirming = (v: boolean) => {
    setKookConfirming(v);
    p.onConfirming(v);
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
          setConfirming(true);
          const ok = await loginKookComplete(poll.me);
          if (mounted) setConfirming(false);
          if (!mounted || !p.active() || session.phase !== "login") return;
          if (ok) {
            p.onSuccess();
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
      () => p.active() && !session.me,
      (active) => {
        if (active) void startQr();
        else stopQr();
      },
    ),
  );

  onCleanup(() => {
    mounted = false;
    setConfirming(false);
    stopQr();
  });

  const canRefresh = () => kookStatus() === "unknown" || kookStatus() === "failed" || Boolean(kookError());

  return (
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
  );
}
