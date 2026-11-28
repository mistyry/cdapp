import { For, Match, Show, Switch, createEffect, createMemo, createSignal, on, onCleanup, onMount } from "solid-js";
import { Portal } from "solid-js/web";
import AppWindow from "lucide-solid/icons/app-window";
import Calendar from "lucide-solid/icons/calendar";
import EighthNotes from "lucide-solid/icons/eighth-notes";
import Gamepad2 from "lucide-solid/icons/gamepad-2";
import MapPin from "lucide-solid/icons/map-pin";
import MessageSquare from "lucide-solid/icons/message-square";
import Radio from "lucide-solid/icons/radio";
import Smartphone from "lucide-solid/icons/smartphone";
import type { ActivityKind, Platform } from "../../lib/api";
import { openDmWith } from "../../stores/session";
import {
  canMessageUser,
  closeUserCard,
  currentUserCardAnchor,
  isUserCardTrigger,
  resolveIsOwner,
  resolveUserCardRoles,
  retryUserCard,
  userCard,
} from "../../stores/userCard";
import {
  activityTitle,
  computeUserCardPosition,
  formatStartedElapsed,
  hexColor,
  resolveUserCardView,
  type UserCardView,
} from "../../stores/userCardView";
import { titleTop } from "../../stores/window";
import Kmd, { OopzBio } from "../message/Kmd";
import Avatar from "./Avatar";

function ActivityGlyph(p: { kind: ActivityKind }) {
  return (
    <Switch fallback={<Gamepad2 size={16} />}>
      <Match when={p.kind === "application"}><AppWindow size={16} /></Match>
      <Match when={p.kind === "music"}><EighthNotes size={16} /></Match>
      <Match when={p.kind === "talk_room"}><Radio size={16} /></Match>
    </Switch>
  );
}

function UserCardAvatar(p: {
  userId: string;
  displayName: string;
  avatarUrl: string;
  online: boolean;
  mobileOnline: boolean;
}) {
  return (
    <div class="user-card-avatar">
      <Avatar
        user={{
          id: p.userId,
          name: p.displayName,
          avatar: p.avatarUrl || undefined,
          online: p.online,
        }}
        size={60}
      />
      <Show
        when={p.mobileOnline}
        fallback={<span class={`user-card-dot ${p.online ? "online" : ""}`} aria-hidden="true" />}
      >
        <span class="user-card-dot mobile" aria-hidden="true">
          <Smartphone size={12} />
        </span>
      </Show>
    </div>
  );
}

function UserCardIdentity(p: { platform: Platform; view: UserCardView; isOwner: boolean }) {
  return (
    <div class="user-card-identity">
      <div class="user-card-name-row">
        <span class="user-card-name" style={{ color: p.view.nameColor }}>{p.view.displayName}</span>
        <Show when={p.isOwner}>
          <span class="user-card-tag owner">{p.platform === "oopz" ? "域主" : "服主"}</span>
        </Show>
        <Show when={p.view.bot}><span class="user-card-tag">机器人</span></Show>
        <Show when={p.view.system}><span class="user-card-tag">系统</span></Show>
        <Show when={p.view.deleted}><span class="user-card-tag danger">已注销</span></Show>
      </div>

      <Show when={p.view.subUsername || p.view.publicId}>
        <div class="user-card-sub">
          <Show when={p.view.subUsername}>
            <span class="user-card-username">{p.view.subUsername}</span>
          </Show>
          <Show when={p.view.publicId}>
            <span class="user-card-id">
              {p.platform === "oopz" ? `ID ${p.view.publicId}` : p.view.publicId}
            </span>
          </Show>
        </div>
      </Show>

      <div class={`user-card-presence ${p.view.online ? "online" : ""}`}>
        <span>{p.view.presenceText}</span>
      </div>
    </div>
  );
}

function UserCardDmButton(p: { onClick: () => void }) {
  return (
    <button type="button" class="user-card-dm" onClick={p.onClick}>
      <MessageSquare size={14} />
      <span>私信</span>
    </button>
  );
}

function UserCardDialog() {
  let root!: HTMLDivElement;
  let scrollBox!: HTMLDivElement;
  const [pos, setPos] = createSignal<{ left: number; top: number }>({ left: -9999, top: -9999 });
  const [bannerBroken, setBannerBroken] = createSignal(false);
  const [actIconBroken, setActIconBroken] = createSignal(false);

  const place = () => {
    const anchor = currentUserCardAnchor();
    if (!anchor || !root) return;
    const w = root.offsetWidth || 320;
    const h = root.offsetHeight || 240;
    setPos(computeUserCardPosition(anchor, w, h, titleTop(), window.innerWidth, window.innerHeight));
  };

  createEffect(on(
    () => [userCard.openSeq, userCard.userId, userCard.platform, userCard.guildId],
    () => {
      setBannerBroken(false);
      setActIconBroken(false);
      if (scrollBox) scrollBox.scrollTop = 0;
      if (root && !root.contains(document.activeElement)) root.focus({ preventScroll: true });
      requestAnimationFrame(place);
    },
  ));

  createEffect(on(() => userCard.profile?.banner, () => setBannerBroken(false), { defer: true }));
  createEffect(on(() => userCard.profile?.activity?.icon, () => setActIconBroken(false), { defer: true }));

  createEffect(on(
    () => [
      userCard.anchor?.left,
      userCard.anchor?.top,
      userCard.anchor?.right,
      userCard.anchor?.bottom,
      userCard.profile?.banner,
      userCard.profile?.activity?.icon,
    ],
    () => requestAnimationFrame(place),
    { defer: true },
  ));

  onMount(() => {
    place();
    root.focus({ preventScroll: true });
    const ro = typeof ResizeObserver !== "undefined" ? new ResizeObserver(place) : null;
    ro?.observe(root);
    const onDown = (e: PointerEvent) => {
      const target = e.target as Node | null;
      if (target && (root.contains(target) || isUserCardTrigger(target))) return;
      closeUserCard(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (document.querySelector("dialog[open]")) return;
      e.preventDefault();
      e.stopPropagation();
      closeUserCard(true);
    };
    document.addEventListener("pointerdown", onDown, true);
    document.addEventListener("keydown", onKey, true);
    window.addEventListener("resize", place);
    onCleanup(() => {
      ro?.disconnect();
      document.removeEventListener("pointerdown", onDown, true);
      document.removeEventListener("keydown", onKey, true);
      window.removeEventListener("resize", place);
    });
  });

  const roles = createMemo(() =>
    resolveUserCardRoles(userCard.profile, userCard.seed, userCard.guildId, userCard.platform),
  );
  const isOwner = createMemo(() => resolveIsOwner(userCard.profile, userCard.guildId, userCard.userId));
  const view = createMemo(() =>
    resolveUserCardView({
      platform: userCard.platform,
      guildId: userCard.guildId,
      profile: userCard.profile,
      seed: userCard.seed,
      roles: roles(),
      isOwner: isOwner(),
      bannerBroken: bannerBroken(),
    }),
  );
  const showDm = createMemo(() => canMessageUser());

  const handleDm = () => {
    const uid = userCard.userId;
    const plat = userCard.platform;
    closeUserCard(false);
    void openDmWith(uid, plat);
  };

  return (
    <Portal>
      <div
        ref={root}
        class={`user-card ${view().bannerUrl ? "has-banner" : ""}`}
        role="dialog"
        aria-modal="false"
        aria-label={view().displayName}
        tabIndex={-1}
        style={{ left: `${pos().left}px`, top: `${pos().top}px` }}
      >
        <div class="user-card-scroll" ref={scrollBox}>
          <Show when={view().bannerUrl}>
            {(src) => (
              <div class="user-card-banner">
                <img
                  src={src()}
                  alt=""
                  draggable={false}
                  referrerPolicy="no-referrer"
                  onError={() => setBannerBroken(true)}
                  onLoad={place}
                />
              </div>
            )}
          </Show>

          <div class="user-card-body">
            <div class="user-card-head">
              <div class="user-card-top">
                <UserCardAvatar
                  userId={userCard.userId}
                  displayName={view().displayName}
                  avatarUrl={view().avatarUrl}
                  online={view().online}
                  mobileOnline={view().mobileOnline}
                />
                <Show when={showDm()}>
                  <UserCardDmButton onClick={handleDm} />
                </Show>
              </div>
              <UserCardIdentity platform={userCard.platform} view={view()} isOwner={isOwner()} />
            </div>

            <Show when={view().activity}>
              {(act) => {
                const elapsedText = () => act().elapsed || formatStartedElapsed(act().startedAt);
                return (
                  <div class="user-card-activity">
                    <div class="user-card-act-icon">
                      <Show when={act().icon && !actIconBroken()} fallback={<ActivityGlyph kind={act().kind} />}>
                        <img
                          src={act().icon!}
                          alt=""
                          draggable={false}
                          referrerPolicy="no-referrer"
                          onError={() => setActIconBroken(true)}
                        />
                      </Show>
                    </div>
                    <div class="user-card-act-body">
                      <div class="user-card-act-title">{activityTitle(act())}</div>
                      <Show when={act().detail}>
                        <div class="user-card-act-sub">{act().detail}</div>
                      </Show>
                      <Show when={elapsedText()}>
                        <div class="user-card-act-sub">{elapsedText()}</div>
                      </Show>
                    </div>
                  </div>
                );
              }}
            </Show>

            <Show when={view().bio}>
              <div class="user-card-section">
                <div class="user-card-label">简介</div>
                <div class={`user-card-bio ${userCard.platform}`}>
                  <Show when={userCard.platform === "kook"} fallback={<OopzBio text={view().bio} />}>
                    <Kmd text={view().bio} jumbo={false} interactiveMentions={false} />
                  </Show>
                </div>
              </div>
            </Show>

            <Show when={view().displayRoles.length > 0}>
              <div class="user-card-section">
                <div class="user-card-label">身份组</div>
                <div class="user-card-roles">
                  <For each={view().displayRoles}>
                    {(role) => (
                      <span class="user-card-role">
                        <span
                          class="user-card-role-dot"
                          style={{ background: hexColor(role.color) }}
                          aria-hidden="true"
                        />
                        <span class="user-card-role-name">{role.name}</span>
                      </span>
                    )}
                  </For>
                </div>
              </div>
            </Show>

            <Show when={view().notInGuild}>
              <div class="user-card-section">
                <div class="user-card-note">{view().notInGuildText}</div>
              </div>
            </Show>

            <Show when={view().hasMeta}>
              <div class="user-card-section">
                <div class="user-card-meta">
                  <Show when={view().region}>
                    <div class="user-card-meta-row">
                      <MapPin size={14} />
                      <span>{view().region}</span>
                    </div>
                  </Show>
                  <Show when={view().joinedPlatform}>
                    <div class="user-card-meta-row">
                      <Calendar size={14} />
                      <span>{view().joinedPlatform}</span>
                    </div>
                  </Show>
                  <Show when={view().joinedGuildDate}>
                    <div class="user-card-meta-row">
                      <Calendar size={14} />
                      <span>加入于 {view().joinedGuildDate}</span>
                    </div>
                  </Show>
                </div>
              </div>
            </Show>

            <Show when={userCard.loading && !userCard.profile}>
              <div class="user-card-note">加载中</div>
            </Show>

            <Show when={userCard.error}>
              {(err) => (
                <div class="user-card-error" role="alert">
                  <span>{err()}</span>
                  <button type="button" class="user-card-retry" onClick={() => void retryUserCard()}>
                    重试
                  </button>
                </div>
              )}
            </Show>
          </div>
        </div>
      </div>
    </Portal>
  );
}

export default function UserCard() {
  return (
    <Show when={userCard.open}>
      <UserCardDialog />
    </Show>
  );
}
