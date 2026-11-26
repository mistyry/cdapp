import { For, Match, Show, Switch, createEffect, createSignal, on } from "solid-js";
import Play from "lucide-solid/icons/play";
import { durationText, type Embed } from "../../lib/content";
import { open } from "./Kmd";

function EmbedThumb(p: { src: string; alt: string; class: string }) {
  const [broken, setBroken] = createSignal(false);
  createEffect(on(() => p.src, () => setBroken(false), { defer: true }));
  return (
    <Show when={!broken()}>
      <img class={p.class} src={p.src} alt={p.alt} loading="lazy" referrerPolicy="no-referrer" onError={() => setBroken(true)} />
    </Show>
  );
}

function LinkEmbed(p: { e: Extract<Embed, { t: "link" }> }) {
  return (
    <div class="embed-card embed-link" style={p.e.color ? { "--embed-accent": p.e.color } : undefined}>
      <div class="embed-body">
        <Show when={p.e.siteName}><div class="embed-site">{p.e.siteName}</div></Show>
        <a class="embed-title link" href={p.e.url} rel="noopener noreferrer" target="_blank" onClick={(ev) => open(ev, p.e.url)}>
          {p.e.title || p.e.url}
        </a>
        <Show when={p.e.description}><div class="embed-desc">{p.e.description}</div></Show>
      </div>
      <Show when={p.e.image}>{(img) => <EmbedThumb src={img()} alt={p.e.title} class="embed-link-img" />}</Show>
    </div>
  );
}

function BiliEmbed(p: { e: Extract<Embed, { t: "bili-video" }> }) {
  const dur = () => (p.e.duration > 0 ? durationText(p.e.duration) : "");
  return (
    <div class="embed-card embed-bili">
      <div class="embed-site">哔哩哔哩视频</div>
      <a class="embed-title link" href={p.e.url} rel="noopener noreferrer" target="_blank" onClick={(ev) => open(ev, p.e.url)}>
        {p.e.title || p.e.url}
      </a>
      <Show when={p.e.pic}>
        {(pic) => (
          <a class="embed-bili-cover" href={p.e.url} rel="noopener noreferrer" target="_blank" onClick={(ev) => open(ev, p.e.url)}>
            <EmbedThumb src={pic()} alt={p.e.title} class="embed-bili-img" />
            <span class="embed-bili-play" aria-hidden="true">
              <Play size={18} fill="currentColor" />
            </span>
            <Show when={dur()}><span class="embed-dur">{dur()}</span></Show>
          </a>
        )}
      </Show>
    </div>
  );
}

function InviteEmbed(p: {
  kind: string;
  name: string;
  channelName?: string;
  icon: string | null;
  url: string | null;
  expired: boolean;
  onlineCount?: number;
  memberCount?: number;
}) {
  const title = () => p.name || (p.expired ? "邀请已失效" : p.kind);
  const initial = () => (title().trim()[0] ?? "邀").toUpperCase();
  const [iconBroken, setIconBroken] = createSignal(false);
  createEffect(on(() => p.icon, () => setIconBroken(false), { defer: true }));
  return (
    <div class={`embed-card embed-invite ${p.expired ? "expired" : ""}`}>
      <div class="embed-invite-icon">
        <Show when={p.icon && !iconBroken()} fallback={<span>{initial()}</span>}>
          <img src={p.icon!} alt="" loading="lazy" referrerPolicy="no-referrer" onError={() => setIconBroken(true)} />
        </Show>
      </div>
      <div class="embed-invite-body">
        <div class="embed-site">{p.kind}</div>
        <div class="embed-invite-name">{title()}</div>
        <Show when={p.channelName}><div class="embed-site">#{p.channelName}</div></Show>
        <div class="embed-invite-meta">
          <Show when={p.expired}><span class="embed-badge expired">已过期</span></Show>
          <Show when={!p.expired && p.onlineCount !== undefined}><span>{p.onlineCount} 人在线</span></Show>
          <Show when={!p.expired && p.memberCount !== undefined}><span>{p.memberCount} 位成员</span></Show>
        </div>
      </div>
      <Show when={!p.expired && p.url}>
        {(u) => (
          <a class="card-btn card-btn-primary embed-invite-btn" href={u()} rel="noopener noreferrer" target="_blank" onClick={(ev) => open(ev, u())}>
            查看邀请
          </a>
        )}
      </Show>
    </div>
  );
}

export default function EmbedView(p: { embeds: Embed[] }) {
  return (
    <div class="msg-embeds">
      <For each={p.embeds}>
        {(e) => (
          <Switch>
            <Match when={e.t === "link" && e}>{(x) => <LinkEmbed e={x()} />}</Match>
            <Match when={e.t === "bili-video" && e}>{(x) => <BiliEmbed e={x()} />}</Match>
            <Match when={e.t === "kook-invite" && e}>
              {(x) => (
                <InviteEmbed
                  kind="服务器邀请"
                  name={x().name}
                  channelName={x().channelName}
                  icon={x().icon}
                  url={x().url}
                  expired={x().expired}
                  onlineCount={x().onlineCount}
                  memberCount={x().memberCount}
                />
              )}
            </Match>
            <Match when={e.t === "oopz-invite" && e}>
              {(x) => (
                <InviteEmbed
                  kind="域邀请"
                  name={x().name}
                  icon={x().avatar}
                  url={x().url}
                  expired={x().expired}
                  onlineCount={x().onlineCount}
                  memberCount={x().memberCount}
                />
              )}
            </Match>
          </Switch>
        )}
      </For>
    </div>
  );
}
