import { Show } from "solid-js";
import CircleDot from "lucide-solid/icons/circle-dot";
import Headphones from "lucide-solid/icons/headphones";
import { logoutKook, logoutOopz, session } from "../../stores/session";

export type OverviewRefs = {
  kookLogin?: HTMLButtonElement;
  kookLogout?: HTMLButtonElement;
  oopzLogin?: HTMLButtonElement;
  oopzLogout?: HTMLButtonElement;
  enter?: HTMLButtonElement;
};

export default function LoginOverview(p: {
  refs: OverviewRefs;
  entering: () => boolean;
  onOpenFocus: (target: "kook" | "oopz") => void;
  onEnter: () => void;
  onLogoutFocus: (target: "kook" | "oopz") => void;
}) {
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

  return (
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
                  ref={(el) => { p.refs.kookLogin = el; }}
                  type="button"
                  class="hub-btn brand"
                  disabled={p.entering()}
                  onClick={() => p.onOpenFocus("kook")}
                >
                  登录
                </button>
              }
            >
              <span class="state-tag">已登录</span>
              <button
                ref={(el) => { p.refs.kookLogout = el; }}
                type="button"
                class="hub-btn danger"
                disabled={p.entering()}
                onClick={() => {
                  void logoutKook();
                  p.onLogoutFocus("kook");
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
                  ref={(el) => { p.refs.oopzLogin = el; }}
                  type="button"
                  class="hub-btn brand"
                  disabled={p.entering()}
                  onClick={() => p.onOpenFocus("oopz")}
                >
                  登录
                </button>
              }
            >
              <span class="state-tag">已登录</span>
              <button
                ref={(el) => { p.refs.oopzLogout = el; }}
                type="button"
                class="hub-btn danger"
                disabled={p.entering()}
                onClick={() => {
                  void logoutOopz();
                  p.onLogoutFocus("oopz");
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
          ref={(el) => { p.refs.enter = el; }}
          type="button"
          class="btn-primary full-btn"
          disabled={!kookLogged() && !oopzLogged()}
          aria-disabled={(!kookLogged() && !oopzLogged()) || p.entering()}
          onClick={p.onEnter}
        >
          {p.entering() ? "进入中" : "进入 cdapp"}
        </button>
      </div>
    </div>
  );
}
