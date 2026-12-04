import { For, Match, Show, Switch, createEffect, createMemo, createSignal } from "solid-js";
import { Portal } from "solid-js/web";
import Folder from "lucide-solid/icons/folder";
import MessageCircleMore from "lucide-solid/icons/message-circle-more";
import RotateCw from "lucide-solid/icons/rotate-cw";
import { DM_VIEW, ui, setUi } from "../../stores/ui";
import {
  collapseAllFolders,
  commitRailDrop,
  currentUnifiedRail,
  dissolveFolder,
  dmUnreadTotal,
  expandAllFolders,
  guildOfAny,
  guildUnread,
  loadFolders,
  loadOopzGuilds,
  loadOpenFolders,
  loadRailOrder,
  openDm,
  selectGuild,
  session,
  toggleFolderOpen,
  updateFolderSettings,
} from "../../stores/session";
import { voice, voiceActive } from "../../stores/voice";
import { sharing } from "../../stores/share";
import { folderTint } from "../../lib/guildFolders";
import type { Platform } from "../../lib/api";
import type { DragSource, DropZone, UnifiedRailItem } from "../../lib/guildRail";
import { GuildScreenMark, GuildVoiceMark } from "../common/icons";
import Avatar from "../common/Avatar";
import Collapse from "../common/Collapse";
import GuildIcon from "../common/GuildIcon";
import GuildFolderMenu, { type FolderMenuTarget } from "./guild/GuildFolderMenu";
import GuildFolderModal from "./guild/GuildFolderModal";
import { useGuildDrag } from "./guild/useGuildDrag";

const press = (f: () => void, hit = ".guild-btn, .me-entry, .folder-btn") => ({
  role: "button" as const, tabIndex: 0,
  onClick: (e: MouseEvent) => (e.target as Element).closest(hit) && f(),
  onKeyDown: (e: KeyboardEvent) => (e.key === "Enter" || e.key === " ") && (e.preventDefault(), f()),
});

const count = (n: number) => (n > 99 ? "99+" : n);

type Mark = "self-share" | "voice" | "screen" | null;
function guildMark(ids: string[]): Mark {
  const vg = voiceActive() ? guildOfAny(voice.channelId)?.id ?? "" : "";
  if (vg && ids.includes(vg)) return sharing() ? "self-share" : "voice";
  return ids.some((id) => {
    const g = session.guilds.find((x) => x.id === id);
    if (!g) return false;
    if ((g.liveCount ?? 0) > 0) return true;
    return g.groups.some((grp) => grp.channels.some((c) => c.users?.some((u) => u.live)));
  }) ? "screen" : null;
}
const MARK_NAME = { "self-share": "正在屏幕共享", voice: "正在语音", screen: "有人在屏幕共享" } as const;

function StatusMark(p: { mark: Mark }) {
  return (
    <Show when={p.mark}>
      {(m) => <span class={`guild-mark ${m()}`} role="img" aria-label={MARK_NAME[m()]}>{m() === "voice" ? <GuildVoiceMark /> : <GuildScreenMark />}</span>}
    </Show>
  );
}

function zoneClass(zone: DropZone | null): string {
  if (!zone) return "";
  return `drop-${zone}`;
}

function GuildEntry(p: {
  id: string;
  platform: Platform;
  topKey?: string;
  folderId?: string;
  dragging: boolean;
  dropZone: DropZone | null;
  onPointerDown: (e: PointerEvent) => void;
  onClickGuild: () => void;
  onContextMenu: (e: MouseEvent) => void;
}) {
  const g = () => session.guilds.find((x) => x.id === p.id);
  const u = () => guildUnread(p.id);
  return (
    <Show when={g()}>
      {(g) => (
        <div
          class={`guild-item ${ui.view === p.id ? "active" : ""} ${u().unread ? "unread" : ""} ${p.dragging ? "dragging" : ""} ${zoneClass(p.dropZone)}`}
          data-tip-side="right"
          data-tip={g().name}
          data-guild-id={p.id}
          data-platform={p.platform}
          data-rail-top-wrap={p.topKey}
          data-rail-platform={p.platform}
          data-rail-kind={p.topKey ? "guild" : undefined}
          data-rail-id={p.id}
          data-rail-member-id={p.folderId ? p.id : undefined}
          aria-label={g().name}
          aria-description={u().mentions ? `${u().mentions} 条提及` : undefined}
          aria-current={ui.view === p.id}
          onPointerDown={p.onPointerDown}
          onContextMenu={p.onContextMenu}
          {...press(p.onClickGuild)}
        >
          <GuildIcon name={g().name} icon={g().icon} />
          <span class="ring" />
          <StatusMark mark={guildMark([p.id])} />
          <Show when={u().mentions}><span class="badge">{count(u().mentions)}</span></Show>
        </div>
      )}
    </Show>
  );
}

function DragGhost(p: { source: DragSource; x: number; y: number; rail: UnifiedRailItem[] }) {
  return (
    <Portal>
      <div class="guild-drag-ghost" style={{ left: `${p.x}px`, top: `${p.y}px` }}>
        <Show
          when={p.source.kind === "guild" && p.source}
          fallback={(() => {
            const src = p.source;
            if (src.kind !== "folder") return null;
            const folder = p.rail.find(
              (it) => it.kind === "folder" && it.platform === src.platform && it.id === src.folderId,
            );
            if (!folder || folder.kind !== "folder") return null;
            return (
              <div class="folder-btn" style={{ "--folder-bg": folderTint(folder.color, 0.22) }}>
                <For each={folder.guildIds.slice(0, 4)}>
                  {(id) => {
                    const g = () => session.guilds.find((x) => x.id === id);
                    return <Show when={g()}>{(g) => <GuildIcon name={g().name} icon={g().icon} size={18} />}</Show>;
                  }}
                </For>
              </div>
            );
          })()}
        >
          {(src) => {
            const g = () => session.guilds.find((x) => x.id === src().guildId);
            return <Show when={g()}>{(g) => <GuildIcon name={g().name} icon={g().icon} />}</Show>;
          }}
        </Show>
      </div>
    </Portal>
  );
}

export default function GuildBar() {
  let scrollEl: HTMLDivElement | undefined;
  const kookGuilds = createMemo(() => session.guilds.filter((g) => (g.platform ?? "kook") === "kook"));
  const rail = createMemo(() => currentUnifiedRail());
  const folders = createMemo(() => rail().filter((it) => it.kind === "folder"));
  const canExpandAll = createMemo(() =>
    folders().some((f) => !session.openFolders[f.platform].includes(f.id)),
  );
  const canCollapseAll = createMemo(() =>
    folders().some((f) => session.openFolders[f.platform].includes(f.id)),
  );

  const [menu, setMenu] = createSignal<{ x: number; y: number; folder: FolderMenuTarget | null } | null>(null);
  const [editing, setEditing] = createSignal<FolderMenuTarget | null>(null);

  createEffect(() => {
    void loadOpenFolders("kook", session.me?.id ?? "");
  });
  createEffect(() => {
    void loadOpenFolders("oopz", session.oopz?.uid ?? "");
  });
  createEffect(() => {
    if (session.me?.id && session.oopz?.uid) void loadRailOrder();
  });

  const drag = useGuildDrag(
    () => scrollEl,
    (source, target, zone) => {
      void commitRailDrop(source, target, zone);
    },
  );

  const openMenu = (e: MouseEvent, folder: FolderMenuTarget | null) => {
    if (!folder && !canExpandAll() && !canCollapseAll()) return;
    e.preventDefault();
    e.stopPropagation();
    let x = e.clientX;
    let y = e.clientY;
    if (x === 0 && y === 0 && e.currentTarget instanceof Element) {
      const r = e.currentTarget.getBoundingClientRect();
      x = r.right + 4;
      y = r.top;
    }
    setMenu({ x, y, folder });
  };

  const bottomUser = () => session.me ?? (session.oopz ? { id: session.oopz.uid, name: session.oopz.name || "OOPZ", avatar: session.oopz.avatar || undefined, online: true } : null);

  return (
    <nav class="guildbar">
      <div class="guild-scroll" ref={scrollEl} onContextMenu={(e) => openMenu(e, null)}>
        <Show when={session.me || session.oopz}>
          <div class={`guild-item ${ui.view === DM_VIEW ? "active" : ""}`} data-tip-side="right" data-tip="私信" aria-label="私信" aria-current={ui.view === DM_VIEW} {...press(openDm)}>
            <div class="guild-btn"><MessageCircleMore size={28} /></div>
            <span class="ring" />
            <Show when={dmUnreadTotal()}>{(n) => <span class="badge">{count(n())}</span>}</Show>
          </div>
          <div class="guild-line" />
        </Show>
        <For each={rail()}>
          {(item) => (
            <Switch>
              <Match when={item.kind === "guild" && item}>
                {(g) => {
                  const src = (): DragSource => ({ kind: "guild", platform: g().platform, guildId: g().id, fromFolderId: null });
                  return (
                    <GuildEntry
                      id={g().id}
                      platform={g().platform}
                      topKey={g().key}
                      dragging={drag.isSource(src())}
                      dropZone={drag.topZone(g().key)}
                      onPointerDown={(e) => drag.start(e, src())}
                      onClickGuild={() => !drag.wasRecentDrag() && void selectGuild(g().id)}
                      onContextMenu={(e) => openMenu(e, null)}
                    />
                  );
                }}
              </Match>
              <Match when={item.kind === "folder" && item}>
                {(f) => {
                  const expanded = () => session.openFolders[f().platform].includes(f().id);
                  const name = () => f().name || "未命名文件夹";
                  const sum = () => f().guildIds.reduce((a, id) => {
                    const u = guildUnread(id);
                    return { unread: a.unread || u.unread, mentions: a.mentions + u.mentions };
                  }, { unread: false, mentions: 0 });
                  const holds = () => f().guildIds.includes(ui.view);
                  const description = () => sum().mentions ? `${sum().mentions} 条提及` : `${f().guildIds.length} 个服务器`;
                  const folderSrc = (): DragSource => ({ kind: "folder", platform: f().platform, folderId: f().id });
                  const topZone = () => drag.topZone(f().key);
                  const folderTarget = (): FolderMenuTarget => ({
                    platform: f().platform,
                    folderId: f().id,
                    name: f().name,
                    color: f().color,
                  });
                  return (
                    <div
                      class={`folder ${expanded() ? "open" : ""} ${drag.isSource(folderSrc()) ? "dragging" : ""} ${topZone() === "before" || topZone() === "after" ? zoneClass(topZone()) : ""}`}
                      style={{ "--folder-bg": folderTint(f().color, 0.22) }}
                      data-folder-id={f().id}
                      data-platform={f().platform}
                      data-rail-top-wrap={f().key}
                      data-rail-platform={f().platform}
                      data-rail-kind="folder"
                      data-rail-id={f().id}
                    >
                      <div
                        class={`guild-item folder-head ${!expanded() && holds() ? "active" : ""} ${!expanded() && sum().unread ? "unread" : ""} ${topZone() === "into" ? "drop-into" : ""}`}
                        data-tip-side="right"
                        data-tip={name()}
                        aria-label={name()}
                        aria-description={description()}
                        aria-expanded={expanded()}
                        onPointerDown={(e) => drag.start(e, folderSrc())}
                        onContextMenu={(e) => openMenu(e, folderTarget())}
                        {...press(() => !drag.wasRecentDrag() && toggleFolderOpen(f().platform, f().id))}
                      >
                        <Show when={expanded()} fallback={
                          <div class="folder-btn">
                            <For each={f().guildIds.slice(0, 4)}>
                              {(id) => {
                                const g = () => session.guilds.find((x) => x.id === id);
                                return <Show when={g()}>{(g) => <GuildIcon name={g().name} icon={g().icon} size={18} />}</Show>;
                              }}
                            </For>
                          </div>
                        }>
                          <div class="folder-btn folder-glyph" style={{ color: folderTint(f().color, 1) }}><Folder size={24} fill="currentColor" /></div>
                        </Show>
                        <span class="ring" />
                        <Show when={!expanded()}><StatusMark mark={guildMark(f().guildIds)} /></Show>
                        <Show when={!expanded() && sum().mentions}><span class="badge">{count(sum().mentions)}</span></Show>
                      </div>
                      <Collapse class="folder-body" open={expanded()} duration={180} trackHeight>
                        <div role="group" aria-label={name()}>
                          <For each={f().guildIds}>
                            {(id) => {
                              const mSrc = (): DragSource => ({
                                kind: "guild",
                                platform: f().platform,
                                guildId: id,
                                fromFolderId: f().id,
                              });
                              return (
                                <GuildEntry
                                  id={id}
                                  platform={f().platform}
                                  folderId={f().id}
                                  dragging={drag.isSource(mSrc())}
                                  dropZone={drag.memberZone(f().platform, f().id, id)}
                                  onPointerDown={(e) => drag.start(e, mSrc())}
                                  onClickGuild={() => !drag.wasRecentDrag() && void selectGuild(id)}
                                  onContextMenu={(e) => openMenu(e, folderTarget())}
                                />
                              );
                            }}
                          </For>
                        </div>
                      </Collapse>
                    </div>
                  );
                }}
              </Match>
            </Switch>
          )}
        </For>
        <Show when={session.me && session.foldersFailed && kookGuilds().length}>
          <div class="guild-item" data-tip-side="right" data-tip="重新加载服务器文件夹" aria-label="重新加载服务器文件夹" {...press(() => void loadFolders())}>
            <div class="guild-btn folder-retry"><RotateCw size={20} /></div>
          </div>
        </Show>
        <Show when={session.oopz && session.oopzLoadFailed}>
          <div class="guild-item" data-tip-side="right" data-tip="重新加载 OOPZ 域列表" aria-label="重新加载 OOPZ 域列表" {...press(() => void loadOopzGuilds())}>
            <div class="guild-btn folder-retry"><RotateCw size={20} /></div>
          </div>
        </Show>
      </div>
      <div class="guildbar-bottom">
        <div class="guild-line" />
        <Show when={bottomUser()}>
          {(u) => (
            <div class="me-entry" data-tip-side="right" data-tip="设置" aria-label="设置" {...press(() => setUi("settings", "account"))}>
              <Avatar user={u()} size={48} status />
            </div>
          )}
        </Show>
      </div>
      <Show when={drag.active()}>
        {(a) => <DragGhost source={a().source} x={a().x} y={a().y} rail={rail()} />}
      </Show>
      <Show when={menu()}>
        {(m) => (
          <GuildFolderMenu
            x={m().x}
            y={m().y}
            folder={m().folder}
            canExpandAll={canExpandAll()}
            canCollapseAll={canCollapseAll()}
            onSettings={(f) => setEditing(f)}
            onDissolve={(f) => void dissolveFolder(f.platform, f.folderId)}
            onExpandAll={expandAllFolders}
            onCollapseAll={collapseAllFolders}
            onClose={() => setMenu(null)}
          />
        )}
      </Show>
      <Show when={editing()}>
        {(f) => (
          <GuildFolderModal
            platform={f().platform}
            folderId={f().folderId}
            initialName={f().name}
            initialColor={f().color}
            onSave={(name, color) => updateFolderSettings(f().platform, f().folderId, name, color)}
            onClose={() => setEditing(null)}
          />
        )}
      </Show>
    </nav>
  );
}
