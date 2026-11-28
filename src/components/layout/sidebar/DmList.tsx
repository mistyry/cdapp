import { For, Show } from "solid-js";
import { loadDms, selectDm, session } from "../../../stores/session";
import { currentChatCode } from "../../../stores/ui";
import Avatar from "../../common/Avatar";
import { DmSkeleton } from "../../common/Skeleton";

export default function DmList() {
  const onScroll = (e: Event) => {
    const el = e.currentTarget as HTMLElement;
    if (el.scrollHeight - el.scrollTop - el.clientHeight < 200) void loadDms(true);
  };
  const l = () => session.dmList;
  return (
    <div class="channel-list dm-list" onScroll={onScroll}>
      <For each={session.dms}>
        {(c) => {
          const user = () => ({ id: c.target.id, name: c.target.nickname || c.target.username || "未知用户", avatar: c.target.avatar || undefined, online: c.target.online, mobileOnline: c.target.online && Boolean(c.target.mobileOnline) });
          const active = () => currentChatCode() === c.code;
          return (
            <div class={`dm ${active() ? "active" : ""} ${c.unread && !active() ? "unread" : ""}`} role="button" tabIndex={0} aria-current={active()} onClick={() => selectDm(c.code)}
              onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); void selectDm(c.code); } }}>
              <Avatar user={user()} size={32} status />
              <div class="dm-info">
                <div class="dm-name">
                  <span class="dm-title">{user().name}</span>
                  <Show when={c.target.system || c.target.bot}>
                    <span class="dm-tags">
                      <Show when={c.target.system}><span class="dm-tag">系统</span></Show>
                      <Show when={c.target.bot}><span class="dm-tag">机器人</span></Show>
                    </span>
                  </Show>
                </div>
                <div class="dm-preview">{c.preview}</div>
              </div>
              <Show when={c.unread && !active()}><span class="badge">{c.unread > 99 ? "99+" : c.unread}</span></Show>
            </div>
          );
        }}
      </For>
      <Show when={l().loading}>
        <Show when={session.dms.length} fallback={<DmSkeleton />}><div class="member-note">加载中</div></Show>
      </Show>
      <Show when={l().failed}><div class="member-note">私信加载失败 <button class="retry" onClick={() => loadDms(l().loaded)}>重试</button></div></Show>
      <Show when={l().loaded && !l().loading && !l().failed && !session.dms.length}><div class="member-note">还没有私信</div></Show>
    </div>
  );
}
