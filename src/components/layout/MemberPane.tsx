import { createEffect, createMemo, For, on, onCleanup, Show } from "solid-js";
import type { MemberActivity, MemberDto } from "../../lib/api";
import { closeMembers, ensureMembers, guildPlatform, openDmWith, loadMoreMembers, platformMeId, refreshMembers, session } from "../../stores/session";
import { groupMembers } from "../../stores/session/memberGroups";
import { DM_VIEW, ui } from "../../stores/ui";
import { anchorOf, closeUserCard, openUserCard } from "../../stores/userCard";
import Avatar from "../common/Avatar";
import { MemberSkeleton } from "../common/Skeleton";

const hex = (c: number) => (c ? `#${c.toString(16).padStart(6, "0")}` : undefined);
const OOPZ_REFRESH_MS = 60_000;

function activityLabel(a: MemberActivity): string {
  switch (a.kind) {
    case "game": return `正在玩 ${a.name}`;
    case "application": return `正在用 ${a.name}`;
    case "music": return `正在听 ${a.name}`;
    case "talk_room": return `语音房 ${a.name}`;
  }
}

function Row(p: { m: MemberDto }) {
  const user = () => ({
    id: p.m.id,
    name: p.m.nickname || p.m.username || "未知用户",
    avatar: p.m.avatar || undefined,
    online: p.m.online,
    mobileOnline: p.m.online && Boolean(p.m.mobileOnline),
  });
  const guildId = () => session.members?.guildId ?? (ui.view && ui.view !== DM_VIEW ? ui.view : "");
  const platform = () => guildPlatform(guildId());
  const canDm = () => !p.m.bot && platformMeId(platform()) !== p.m.id;
  const openCard = (el: HTMLElement) => {
    void openUserCard({
      userId: p.m.id,
      platform: platform(),
      guildId: guildId() || undefined,
      anchor: anchorOf(el),
      trigger: el,
      seed: {
        id: p.m.id,
        username: p.m.username,
        nickname: p.m.nickname,
        identifyNum: p.m.identifyNum,
        publicId: platform() === "oopz" ? p.m.pid || p.m.commonId || p.m.identifyNum : p.m.identifyNum ? `#${p.m.identifyNum}` : "",
        avatar: p.m.avatar,
        online: p.m.online,
        mobileOnline: p.m.online && Boolean(p.m.mobileOnline),
        bot: p.m.bot,
        color: hex(p.m.color),
        roleIds: p.m.roles,
        activity: p.m.online ? p.m.activity : undefined,
      },
    });
  };
  const openDm = () => {
    if (!canDm()) return;
    closeUserCard(false);
    void openDmWith(p.m.id, platform());
  };
  return (
    <div class={`member ${p.m.online ? "" : "offline"}`}
      role="button" tabIndex={0} aria-label={`查看 ${user().name} 的资料`}
      onClick={(e) => openCard(e.currentTarget)}
      onDblClick={openDm}
      onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); openCard(e.currentTarget); } }}>
      <Avatar user={user()} size={32} status />
      <div class="info">
        <div class="nm" style={{ color: hex(p.m.color) }}>{user().name}<Show when={p.m.bot}><span class="bot-tag">机器人</span></Show></div>
        <Show when={p.m.online && p.m.activity}>
          {(act) => <div class="act">{activityLabel(act())}</div>}
        </Show>
      </div>
    </div>
  );
}

export default function MemberPane() {
  createEffect(on(() => [ui.view, ui.target, ui.showMembers] as const, () => {
    if (ui.view !== DM_VIEW && ui.showMembers) void ensureMembers();
  }));
  createEffect(() => {
    const t = ui.target;
    if (t.kind !== "channel" || guildPlatform(t.guildId) !== "oopz") return;
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") void refreshMembers(true);
    }, OOPZ_REFRESH_MS);
    onCleanup(() => window.clearInterval(timer));
  });
  onCleanup(closeMembers);
  const list = () => session.members;
  const groups = createMemo(() => {
    const l = list();
    if (!l) return [];
    const acc = session.access[l.guildId];
    return groupMembers(l, acc?.data?.roles);
  });
  const onScroll = (e: Event) => {
    const el = e.currentTarget as HTMLElement;
    if (el.scrollHeight - el.scrollTop - el.clientHeight < 200) void loadMoreMembers();
  };
  const pending = () => !list() || (!list()!.items.length && !list()!.failed && (list()!.loading || list()!.page === 0));
  return (
    <aside class="members" onScroll={onScroll}>
      <div class="members-content">
        <Show when={!pending() && list()} fallback={<MemberSkeleton />}>
          {(l) => (
            <>
              <For each={groups()}>
                {(g) => {
                  const label = () => g.title || "身份组";
                  return (
                    <>
                      <div class="member-title" data-group-kind={g.kind}>
                        <span class="member-title-name">{label()}</span>
                        {" "}
                        <span class="member-title-count">- {g.count}</span>
                      </div>
                      <For each={g.items}>{(m) => <Row m={m} />}</For>
                    </>
                  );
                }}
              </For>
              <Show when={l().loading}><div class="member-note">加载中</div></Show>
              <Show when={l().failed}>
                <div class="member-note">成员加载失败 <button class="retry" onClick={() => refreshMembers()}>重试</button></div>
              </Show>
              <Show when={!l().loading && !l().failed && !l().items.length && l().page > 0}><div class="member-note">没有成员</div></Show>
            </>
          )}
        </Show>
      </div>
    </aside>
  );
}
