import { For, Show } from "solid-js";
import type { Guild } from "../../stores/types";
import { accessState, retryAccess, session, visible } from "../../stores/session";
import { DM_VIEW, currentChannelId, setUi, ui } from "../../stores/ui";
import { ChannelSkeleton } from "../common/Skeleton";
import { Caret } from "../common/icons";
import ChannelItem from "./sidebar/ChannelItem";
import DmList from "./sidebar/DmList";
import VoiceBox from "./sidebar/VoiceBox";

export default function ChannelSidebar() {
  const guild = (): Guild => session.guilds.find((g) => g.id === ui.view) ?? { id: "", name: "", groups: [] };
  const title = () => (ui.view === DM_VIEW ? "私信" : guild().name || (session.oopz && !session.me ? "OOPZ" : ""));
  return (
    <aside class="sidebar">
      <div class="sidebar-top">
        <div class="sidebar-title">
          <span>{title()}</span>
          <Show when={ui.view !== DM_VIEW && guild().platform === "oopz"}>
            <span class="platform-tag">OOPZ</span>
          </Show>
        </div>
      </div>
      <div class="sidebar-line" />
      <Show when={ui.view === DM_VIEW}><DmList /></Show>
      <Show when={ui.view !== DM_VIEW && guild().id && accessState(guild().id) !== "ready"}>
        <div class="access-note">
          <Show when={accessState(guild().id) === "failed"} fallback="正在读取频道权限">
            无法读取频道权限 <button class="retry" onClick={() => void retryAccess(guild().id)}>重试</button>
          </Show>
        </div>
      </Show>
      <div class="channel-list" hidden={ui.view === DM_VIEW}>
        <Show when={guild().id && !guild().loaded && !guild().failed && !guild().groups.length}>
          <ChannelSkeleton />
        </Show>
        <For each={guild().groups}>
          {(grp) => {
            const key = () => `${guild().id}/${grp.id}`;
            const open = () => grp.loose || !ui.collapsed[key()];
            return (
              <>
                <Show when={!grp.loose && grp.channels.some(visible)}>
                  <div class={`group ${open() ? "" : "collapsed"}`} role="button" tabIndex={0} aria-expanded={open()} onClick={() => setUi("collapsed", key(), (v) => !v)}
                    onKeyDown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); setUi("collapsed", key(), (v) => !v); } }}>
                    <span class="caret"><Caret /></span>
                    <span class="name">{grp.name}</span>
                  </div>
                </Show>
                <For each={grp.channels.filter((c) => visible(c) && (open() || c.id === currentChannelId()))}>
                  {(c) => <ChannelItem c={c} platform={guild().platform ?? "kook"} />}
                </For>
              </>
            );
          }}
        </For>
      </div>
      <Show when={session.me || session.oopz}><VoiceBox /></Show>
    </aside>
  );
}
