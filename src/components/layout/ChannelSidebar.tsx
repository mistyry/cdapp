import { For, Show, createEffect, createMemo, createSelector, createSignal } from "solid-js";
import { Portal } from "solid-js/web";
import Plus from "lucide-solid/icons/plus";
import { api } from "../../lib/api";
import type { ChannelSortPlan } from "../../lib/channelSort";
import type { Guild, Platform } from "../../stores/types";
import {
  accessState,
  channelById,
  channelCapsIn,
  guildById,
  guildCapsOf,
  reloadChannels,
  report,
  retryAccess,
  session,
} from "../../stores/session";
import { DM_VIEW, currentChannelId, ui } from "../../stores/ui";
import { closeUserCard } from "../../stores/userCard";
import { ChannelSkeleton } from "../common/Skeleton";
import KookChannelMenu, {
  hasKookMenuActions,
  type KookMenuTarget,
} from "../channel/kook/KookChannelMenu";
import OopzChannelMenu, {
  hasOopzMenuActions,
  type OopzMenuTarget,
} from "../channel/oopz/OopzChannelMenu";
import ChannelGroup from "./sidebar/ChannelGroup";
import ChannelModals, {
  modalForKookAction,
  modalForOopzAction,
  type SidebarModalState,
} from "./sidebar/ChannelModals";
import DmList from "./sidebar/DmList";
import VoiceBox from "./sidebar/VoiceBox";
import { useChannelDrag } from "./sidebar/useChannelDrag";

const EMPTY_GUILD: Guild = { id: "", name: "", groups: [] };

type SidebarMenuState =
  | { platform: "kook"; x: number; y: number; target: KookMenuTarget }
  | { platform: "oopz"; x: number; y: number; target: OopzMenuTarget };

function menuCoords(e: MouseEvent): { x: number; y: number } {
  if (e.clientX === 0 && e.clientY === 0 && e.currentTarget instanceof Element) {
    const r = e.currentTarget.getBoundingClientRect();
    return { x: r.left + 8, y: r.bottom + 4 };
  }
  return { x: e.clientX, y: e.clientY };
}

export default function ChannelSidebar() {
  let listEl: HTMLDivElement | undefined;
  const guild = createMemo<Guild>(() => guildById(ui.view) ?? EMPTY_GUILD);
  const platform = createMemo<Platform>(() => guild().platform ?? "kook");
  const isSelected = createSelector(currentChannelId);
  const title = () =>
    ui.view === DM_VIEW ? "私信" : guild().name || (session.oopz && !session.me ? "OOPZ" : "");

  const [menu, setMenu] = createSignal<SidebarMenuState | null>(null);
  const [modal, setModal] = createSignal<SidebarModalState | null>(null);
  let sortBusy = false;

  const loading = createMemo(() => {
    const g = guild();
    if (!g.id || g.failed) return false;
    const st = accessState(g.id);
    if (st === "failed") return false;
    return (!g.loaded && !g.groups.length) || st === "loading";
  });

  const readyGroups = createMemo(() => {
    const g = guild();
    return g.id && accessState(g.id) === "ready" ? g.groups : [];
  });

  const guildCaps = createMemo(() => {
    const g = guild();
    if (!g.id || ui.view === DM_VIEW || accessState(g.id) !== "ready") return null;
    return guildCapsOf(g.id);
  });

  const canHeaderManage = createMemo(() => {
    const gc = guildCaps();
    return Boolean(gc && (gc.manageChannels || gc.manageCategories));
  });

  const openMenu = (
    e: MouseEvent,
    target: KookMenuTarget | OopzMenuTarget,
    coords?: { x: number; y: number },
  ) => {
    const p = platform();
    if (p === "oopz") {
      const t = target as OopzMenuTarget;
      if (!hasOopzMenuActions(t)) return;
      e.preventDefault();
      e.stopPropagation();
      closeUserCard(false);
      const pos = coords ?? menuCoords(e);
      setMenu({ platform: "oopz", x: pos.x, y: pos.y, target: t });
      return;
    }
    const t = target as KookMenuTarget;
    if (!hasKookMenuActions(t)) return;
    e.preventDefault();
    e.stopPropagation();
    closeUserCard(false);
    const pos = coords ?? menuCoords(e);
    setMenu({ platform: "kook", x: pos.x, y: pos.y, target: t });
  };

  const openHeaderMenuFromButton = (e: MouseEvent) => {
    const g = guild();
    if (!g.id || !canHeaderManage()) return;
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    openMenu(e, { kind: "guild", guildId: g.id, name: g.name }, { x: r.left, y: r.bottom + 4 });
  };

  const handleDrop = async (plan: ChannelSortPlan, dragGuildId: string) => {
    const g = guild();
    if (!g.id || g.id !== dragGuildId || ui.view !== g.id || sortBusy) return;
    const targetGuildId = g.id;
    sortBusy = true;
    try {
      if (plan.kind === "kook_sort") {
        await api.kookChannelSort(plan.channelId, plan.level, plan.parentId, targetGuildId);
        await reloadChannels(targetGuildId);
        if (plan.askSync && ui.view === targetGuildId) {
          const hit = channelById(plan.channelId);
          if (
            hit &&
            hit.guildId === targetGuildId &&
            channelCapsIn(targetGuildId, "kook", hit.channel)?.canManagePermissions
          ) {
            setModal({
              kind: "kook_sync",
              guildId: targetGuildId,
              channelId: plan.channelId,
              channelName: hit.channel.name,
            });
          }
        }
      } else if (plan.kind === "oopz_group_drag") {
        await api.oopzGroupDrag(targetGuildId, plan.groups);
        await reloadChannels(targetGuildId);
      } else if (plan.kind === "oopz_channel_drag") {
        await api.oopzChannelDrag(targetGuildId, plan.channelId, plan.channels, plan.groupId);
        await reloadChannels(targetGuildId);
      }
    } catch (e) {
      report(e);
      void reloadChannels(targetGuildId);
    } finally {
      sortBusy = false;
    }
  };

  const drag = useChannelDrag(
    () => listEl,
    () => guild().id,
    platform,
    readyGroups,
    (plan, dragGuildId) => void handleDrop(plan, dragGuildId),
  );

  createEffect(() => {
    void ui.view;
    setMenu(null);
    drag.cancel();
  });

  const showLooseDrop = createMemo(() => {
    const a = drag.active();
    return Boolean(a && a.source.kind === "channel" && a.source.groupId !== null);
  });

  return (
    <aside class="sidebar">
      <div
        class="sidebar-top"
        onContextMenu={(e) => {
          const g = guild();
          if (ui.view !== DM_VIEW && g.id && accessState(g.id) === "ready") {
            openMenu(e, { kind: "guild", guildId: g.id, name: g.name });
          }
        }}
      >
        <div class="sidebar-title">
          <span>{title()}</span>
          <Show when={ui.view !== DM_VIEW && Boolean(guild().id)}>
            <span class="platform-tag">{platform() === "oopz" ? "OOPZ" : "KOOK"}</span>
          </Show>
        </div>
        <Show when={canHeaderManage()}>
          <button
            type="button"
            class="icon-btn sidebar-add-btn"
            data-sidebar-add="true"
            data-tip="创建"
            aria-label="创建"
            aria-haspopup="menu"
            onClick={openHeaderMenuFromButton}
          >
            <Plus size={16} stroke-width={2} />
          </button>
        </Show>
      </div>
      <div class="sidebar-line" />
      <Show when={ui.view === DM_VIEW}>
        <DmList />
      </Show>
      <Show when={ui.view !== DM_VIEW && guild().id && accessState(guild().id) === "failed"}>
        <div class="access-note">
          无法读取频道权限{" "}
          <button class="retry" onClick={() => void retryAccess(guild().id)}>重试</button>
        </div>
      </Show>
      <div class="channel-list-wrap" hidden={ui.view === DM_VIEW}>
        <Show when={showLooseDrop()}>
          <div
            class={`loose-drop-zone ${drag.looseDropActive() ? "active drop-into" : ""}`}
            data-ch-drag-kind="loose"
          >
            {platform() === "oopz" ? "移至无分类" : "移至无分组"}
          </div>
        </Show>
        <div
          class="channel-list"
          ref={listEl}
          onContextMenu={(e) => {
            if (e.target !== e.currentTarget) return;
            const g = guild();
            if (ui.view !== DM_VIEW && g.id && accessState(g.id) === "ready") {
              openMenu(e, { kind: "guild", guildId: g.id, name: g.name });
            }
          }}
        >
          <Show when={loading()}>
            <ChannelSkeleton />
          </Show>
          <For each={readyGroups()}>
            {(grp) => (
              <ChannelGroup
                guildId={guild().id}
                platform={platform()}
                grp={grp}
                isSelected={isSelected}
                canCreateChannel={Boolean(guildCaps()?.manageChannels)}
                catDragging={drag.isSourceCategory(grp.id)}
                catDropZone={drag.categoryDropZone(grp.id)}
                isChannelDragging={drag.isSourceChannel}
                channelDropZone={drag.channelDropZone}
                wasRecentDrag={drag.wasRecentDrag}
                onStartDrag={(e, source, label) => drag.start(e, source, label)}
                onCategoryMenu={(e, g) => openMenu(e, { kind: "category", guildId: guild().id, group: g })}
                onChannelMenu={(e, ch) => openMenu(e, { kind: "channel", guildId: guild().id, channel: ch })}
                onQuickCreate={(gid) => {
                  setModal(
                    platform() === "oopz"
                      ? { kind: "oopz_channel_create", spec: { mode: "create", area: guild().id, defaultGroupId: gid } }
                      : { kind: "kook_channel", spec: { mode: "create", guildId: guild().id, defaultKind: "text", defaultParentId: gid } },
                  );
                }}
              />
            )}
          </For>
        </div>
      </div>
      <Show when={session.me || session.oopz}>
        <VoiceBox />
      </Show>

      <Show when={drag.active()}>
        {(a) => (
          <Portal>
            <div class="channel-drag-ghost" style={{ left: `${a().x + 12}px`, top: `${a().y - 12}px` }}>
              {a().label}
            </div>
          </Portal>
        )}
      </Show>

      <Show when={menu()}>
        {(m) => (
          <Show
            when={m().platform === "oopz"}
            fallback={
              <KookChannelMenu
                x={m().x}
                y={m().y}
                target={m().target as KookMenuTarget}
                onAction={(act) => setModal(modalForKookAction(act))}
                onClose={() => setMenu(null)}
              />
            }
          >
            <OopzChannelMenu
              x={m().x}
              y={m().y}
              target={m().target as OopzMenuTarget}
              onAction={(act) => setModal(modalForOopzAction(act))}
              onClose={() => setMenu(null)}
            />
          </Show>
        )}
      </Show>

      <ChannelModals modal={modal()} onClose={() => setModal(null)} />
    </aside>
  );
}
