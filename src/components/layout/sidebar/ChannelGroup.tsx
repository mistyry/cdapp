import { For, Show, createMemo } from "solid-js";
import Plus from "lucide-solid/icons/plus";
import {
  channelBucket,
  isSortableChannel,
  type ChannelDragSource,
  type ChannelDropZone,
} from "../../../lib/channelSort";
import type { Channel, Group, Platform } from "../../../stores/types";
import {
  categoryCapsIn,
  channelCapsIn,
  visibleIn,
} from "../../../stores/session";
import { currentChannelId, setUi, ui } from "../../../stores/ui";
import Collapse from "../../common/Collapse";
import { Caret } from "../../common/icons";
import ChannelItem from "./ChannelItem";

export default function ChannelGroup(p: {
  guildId: string;
  platform: Platform;
  grp: Group;
  isSelected: (id: string) => boolean;
  canCreateChannel: boolean;
  catDragging: boolean;
  catDropZone: ChannelDropZone | null;
  isChannelDragging: (id: string) => boolean;
  channelDropZone: (id: string) => "before" | "after" | null;
  wasRecentDrag: () => boolean;
  onStartDrag: (e: PointerEvent, source: ChannelDragSource, label: string) => void;
  onCategoryMenu: (e: MouseEvent, grp: Group) => void;
  onChannelMenu: (e: MouseEvent, ch: Channel) => void;
  onQuickCreate: (groupId: string) => void;
}) {
  const key = () => `${p.guildId}/${p.grp.id}`;
  const open = createMemo(() => Boolean(p.grp.loose) || !ui.collapsed[key()]);
  const visibleChannels = createMemo(() =>
    p.grp.channels.filter((c) => visibleIn(p.guildId, p.platform, c)),
  );
  const activeChannelList = createMemo(() => {
    const cur = currentChannelId();
    if (!cur) return [];
    return visibleChannels().filter((c) => c.id === cur);
  });
  const hasActive = createMemo(() => activeChannelList().length > 0);
  const shownChannels = createMemo<Channel[]>((prev) => {
    if (open()) return visibleChannels();
    if (hasActive()) return activeChannelList();
    return prev ?? [];
  });
  const catCaps = createMemo(() => categoryCapsIn(p.guildId, p.platform, p.grp));
  const canSortCat = createMemo(() => !p.grp.loose && Boolean(catCaps()?.canSort));
  const showCategory = createMemo(
    () =>
      !p.grp.loose &&
      (visibleChannels().length > 0 ||
        (Boolean(catCaps()?.canView) &&
          (p.canCreateChannel ||
            Boolean(
              catCaps()?.canEdit ||
                catCaps()?.canDelete ||
                catCaps()?.canManagePermissions ||
                catCaps()?.canSort,
            )))),
  );
  const toggle = () => setUi("collapsed", key(), (v) => !v);
  return (
    <>
      <Show when={showCategory()}>
        <div
          class={`group ${open() ? "" : "collapsed"} ${p.catDragging ? "dragging" : ""} ${p.catDropZone ? `drop-${p.catDropZone}` : ""}`}
          data-group-id={p.grp.id}
          data-ch-drag-kind="category"
          data-ch-drag-id={p.grp.id}
          onPointerDown={(e) => {
            if (canSortCat()) {
              p.onStartDrag(e, { kind: "category", groupId: p.grp.id }, p.grp.name);
            }
          }}
          onContextMenu={(e) => p.onCategoryMenu(e, p.grp)}
        >
          <button
            type="button"
            class="group-toggle"
            aria-expanded={open()}
            onClick={() => !p.wasRecentDrag() && toggle()}
          >
            <span class="caret">
              <Caret />
            </span>
            <span class="name">{p.grp.name}</span>
          </button>
          <Show when={p.canCreateChannel}>
            <button
              type="button"
              class="group-add-btn"
              data-tip="创建频道"
              aria-label="创建频道"
              data-group-add={p.grp.id}
              onClick={(e) => {
                e.stopPropagation();
                p.onQuickCreate(p.grp.id);
              }}
            >
              <Plus size={14} stroke-width={2} />
            </button>
          </Show>
        </div>
      </Show>
      <Show
        when={!p.grp.loose}
        fallback={
          <For each={visibleChannels()}>
            {(c) => {
              const canSort = () =>
                isSortableChannel(c) &&
                Boolean(channelCapsIn(p.guildId, p.platform, c)?.canSort);
              return (
                <ChannelItem
                  guildId={p.guildId}
                  platform={p.platform}
                  groupId={null}
                  c={c}
                  active={p.isSelected(c.id)}
                  dragging={p.isChannelDragging(c.id)}
                  dropZone={p.channelDropZone(c.id)}
                  canSort={canSort()}
                  wasRecentDrag={p.wasRecentDrag}
                  onDragStart={(e) =>
                    p.onStartDrag(
                      e,
                      { kind: "channel", channelId: c.id, groupId: null, bucket: channelBucket(c) },
                      c.name,
                    )
                  }
                  onContextMenu={(e) => p.onChannelMenu(e, c)}
                />
              );
            }}
          </For>
        }
      >
        <Collapse
          class="group-body"
          open={open() || hasActive()}
          duration={180}
          trackHeight
          resizeKey={open()}
        >
          <For each={shownChannels()}>
            {(c) => {
              const groupId = p.grp.id;
              const canSort = () =>
                isSortableChannel(c) &&
                Boolean(channelCapsIn(p.guildId, p.platform, c)?.canSort) &&
                (p.platform !== "kook" || Boolean(catCaps()?.canSort));
              return (
                <ChannelItem
                  guildId={p.guildId}
                  platform={p.platform}
                  groupId={groupId}
                  c={c}
                  active={p.isSelected(c.id)}
                  dragging={p.isChannelDragging(c.id)}
                  dropZone={p.channelDropZone(c.id)}
                  canSort={canSort()}
                  wasRecentDrag={p.wasRecentDrag}
                  onDragStart={(e) =>
                    p.onStartDrag(
                      e,
                      { kind: "channel", channelId: c.id, groupId, bucket: channelBucket(c) },
                      c.name,
                    )
                  }
                  onContextMenu={(e) => p.onChannelMenu(e, c)}
                />
              );
            }}
          </For>
        </Collapse>
      </Show>
    </>
  );
}
