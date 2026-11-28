import { For, Show, createMemo, createSelector } from "solid-js";
import type { Group, Guild, Platform } from "../../stores/types";
import { accessState, guildById, retryAccess, session, visibleIn } from "../../stores/session";
import { DM_VIEW, currentChannelId, setUi, ui } from "../../stores/ui";
import { ChannelSkeleton } from "../common/Skeleton";
import { Caret } from "../common/icons";
import ChannelItem from "./sidebar/ChannelItem";
import DmList from "./sidebar/DmList";
import VoiceBox from "./sidebar/VoiceBox";

const EMPTY_GUILD: Guild = { id: "", name: "", groups: [] };

function ChannelGroup(p: { guildId: string; platform: Platform; grp: Group; isSelected: (id: string) => boolean }) {
  const key = () => `${p.guildId}/${p.grp.id}`;
  const open = createMemo(() => Boolean(p.grp.loose) || !ui.collapsed[key()]);
  const visibleChannels = createMemo(() =>
    p.grp.channels.filter((c) => visibleIn(p.guildId, p.platform, c)),
  );
  const shownChannels = createMemo(() => {
    const list = visibleChannels();
    if (open()) return list;
    const cur = currentChannelId();
    return list.filter((c) => c.id === cur);
  });
  const toggle = () => setUi("collapsed", key(), (v) => !v);
  return (
    <>
      <Show when={!p.grp.loose && visibleChannels().length > 0}>
        <div
          class={`group ${open() ? "" : "collapsed"}`}
          role="button"
          tabIndex={0}
          aria-expanded={open()}
          onClick={toggle}
          onKeyDown={(e) => {
            if (e.key === "Enter" || e.key === " ") {
              e.preventDefault();
              toggle();
            }
          }}
        >
          <span class="caret"><Caret /></span>
          <span class="name">{p.grp.name}</span>
        </div>
      </Show>
      <For each={shownChannels()}>
        {(c) => <ChannelItem guildId={p.guildId} platform={p.platform} c={c} active={p.isSelected(c.id)} />}
      </For>
    </>
  );
}

export default function ChannelSidebar() {
  const guild = createMemo<Guild>(() => guildById(ui.view) ?? EMPTY_GUILD);
  const platform = createMemo<Platform>(() => guild().platform ?? "kook");
  const isSelected = createSelector(currentChannelId);
  const title = () => (ui.view === DM_VIEW ? "私信" : guild().name || (session.oopz && !session.me ? "OOPZ" : ""));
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
  return (
    <aside class="sidebar">
      <div class="sidebar-top">
        <div class="sidebar-title">
          <span>{title()}</span>
          <Show when={ui.view !== DM_VIEW && Boolean(guild().id)}>
            <span class="platform-tag">{platform() === "oopz" ? "OOPZ" : "KOOK"}</span>
          </Show>
        </div>
      </div>
      <div class="sidebar-line" />
      <Show when={ui.view === DM_VIEW}><DmList /></Show>
      <Show when={ui.view !== DM_VIEW && guild().id && accessState(guild().id) === "failed"}>
        <div class="access-note">
          无法读取频道权限 <button class="retry" onClick={() => void retryAccess(guild().id)}>重试</button>
        </div>
      </Show>
      <div class="channel-list" hidden={ui.view === DM_VIEW}>
        <Show when={loading()}>
          <ChannelSkeleton />
        </Show>
        <For each={readyGroups()}>
          {(grp) => <ChannelGroup guildId={guild().id} platform={platform()} grp={grp} isSelected={isSelected} />}
        </For>
      </div>
      <Show when={session.me || session.oopz}><VoiceBox /></Show>
    </aside>
  );
}
