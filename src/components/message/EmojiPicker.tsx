import { For, Show, createMemo, createSignal, onCleanup, onMount } from "solid-js";
import Clock from "lucide-solid/icons/clock";
import Lock from "lucide-solid/icons/lock";
import Search from "lucide-solid/icons/search";
import User from "lucide-solid/icons/user";
import { UNICODE_GROUPS, gridMove, search, unavailable, type Pick, type Purpose } from "../../lib/emoji";
import { emojiUrl } from "../../lib/kmarkdown";
import { allCustom, emoji, ensureEmojis, noteRecent, shownGuilds } from "../../stores/emoji";
import { session } from "../../stores/session";
import GuildIcon from "../common/GuildIcon";

type Section = { key: string; title: string; icon?: string; items: Pick[] };

const CELL = 36;

function Glyph(p: { pick: Pick; size: number }) {
  const [broken, setBroken] = createSignal(false);
  return (
    <Show when={p.pick.kind === "custom" && p.pick} fallback={<span class="ep-char" style={{ "font-size": `${p.size - 6}px` }}>{(p.pick as { char: string }).char}</span>}>
      {(c) => (
        <Show when={!broken()} fallback={<span class="ep-broken">{c().name.slice(0, 2)}</span>}>
          <img src={emojiUrl(c().id)} alt="" width={p.size} height={p.size} loading="lazy" referrerPolicy="no-referrer" draggable={false} onError={() => setBroken(true)} />
        </Show>
      )}
    </Show>
  );
}

export default function EmojiPicker(p: { purpose: Purpose; onPick: (x: Pick) => void; onClose: (refocus: boolean) => void; class?: string; style?: Record<string, string>; trigger?: () => HTMLElement | undefined; onReflow?: () => void }) {
  let root!: HTMLDivElement;
  let input!: HTMLInputElement;
  let body!: HTMLDivElement;
  const [query, setQuery] = createSignal("");
  const [active, setActive] = createSignal(0);
  const [cols, setCols] = createSignal(8);

  onMount(() => {
    void ensureEmojis();
    input.focus();
    const fit = () => {
      const cs = getComputedStyle(body);
      const w = body.clientWidth - parseFloat(cs.paddingLeft) - parseFloat(cs.paddingRight);
      setCols(Math.max(1, Math.floor(w / CELL)));
    };
    fit();
    const ro = new ResizeObserver(fit);
    ro.observe(body);
    onCleanup(() => ro.disconnect());
  });
  const onDown = (e: PointerEvent) => {
    const t = e.target as Node;
    if (!root.contains(t) && !p.trigger?.()?.contains(t)) p.onClose(false);
  };
  const onScroll = (e: Event) => {
    if (!root.contains(e.target as Node)) p.onReflow?.();
  };
  const onResize = () => p.onReflow?.();
  document.addEventListener("pointerdown", onDown, true);
  if (p.onReflow) {
    document.addEventListener("scroll", onScroll, true);
    window.addEventListener("resize", onResize);
  }
  onCleanup(() => {
    document.removeEventListener("pointerdown", onDown, true);
    document.removeEventListener("scroll", onScroll, true);
    window.removeEventListener("resize", onResize);
  });

  const isOopz = () => p.purpose.platform === "oopz";
  const recentSec = createMemo<Section | null>(() => {
    const items = isOopz() ? emoji.recent.filter((x) => x.kind === "unicode") : [...emoji.recent];
    return items.length ? { key: "recent", title: "最近使用", items } : null;
  });
  const personalSec = createMemo<Section>(() =>
    ({ key: "personal", title: "个人表情", items: emoji.personal.map((x): Pick => ({ kind: "custom", ...x, guildId: "" })) }));
  const guildSecs = createMemo<Section[]>(() => shownGuilds(p.purpose.guildId)
    .map((g) => ({ key: `g:${g.guildId}`, title: g.name || "服务器表情", icon: g.icon, items: g.items.map((x): Pick => ({ kind: "custom", ...x, guildId: g.guildId })) })));
  const unicodeSecs = createMemo<Section[]>(() => UNICODE_GROUPS.map((grp) => ({
    key: `u:${grp.id}`, title: grp.name,
    items: emoji.unicode.filter((u) => u.group === grp.id).map((u): Pick => ({ kind: "unicode", char: u.char, name: u.name })),
  })).filter((x) => x.items.length));
  const guildOf = (gid: string, name: string, icon?: string) => {
    const g = session.guilds.find((x) => x.id === gid);
    return { name: g?.name ?? name, icon: g ? g.icon : icon };
  };
  const groupLocked = (sec: Section) => sec.items.length > 0 && sec.items.every((x) => unavailable(x, p.purpose));
  type Tab = { key: string; title: string; guild?: { name: string; icon?: string }; locked?: boolean };
  const tabs = createMemo<Tab[]>(() => {
    if (isOopz() || !session.me) return [{ key: "recent", title: "最近" }];
    return [
      { key: "recent", title: "最近" },
      { key: "personal", title: "个人表情", locked: groupLocked(personalSec()) },
      ...guildSecs().map((g) => {
        const guild = guildOf(g.key.slice(2), g.title, g.icon);
        return { key: g.key, title: guild.name, guild, locked: groupLocked(g) };
      }),
    ];
  });
  const [tab, setTab] = createSignal("recent");
  const current = () => (tabs().some((t) => t.key === tab()) ? tab() : "recent");
  const sections = createMemo<Section[]>(() => {
    const k = current();
    if (k === "recent") return [recentSec(), ...unicodeSecs()].filter((x): x is Section => Boolean(x));
    if (k === "personal") return [personalSec()];
    return guildSecs().filter((g) => g.key === k);
  });
  const switchTab = (k: string) => {
    setTab(k);
    setActive(0);
    body.scrollTop = 0;
  };
  const results = createMemo(() => (query().trim() ? search(emoji.unicode, isOopz() || !session.me ? [] : allCustom(), query()) : null));
  const flat = createMemo(() => results() ?? sections().flatMap((s) => s.items));

  const why = (x: Pick) => unavailable(x, p.purpose);
  const choose = (x: Pick) => {
    if (why(x)) return;
    noteRecent(x);
    p.onPick(x);
  };

  const focusCell = (i: number) => {
    const list = flat();
    if (!list.length) return;
    const n = Math.max(0, Math.min(list.length - 1, i));
    setActive(n);
    const cell = body.querySelector<HTMLElement>(`[data-i="${n}"]`);
    cell?.focus({ preventScroll: true });
    cell?.scrollIntoView({ block: "nearest" });
  };
  const bounds = () => (results() ? [{ start: 0, len: results()!.length }] : sections().map((x, i) => ({ start: offsets()[i], len: x.items.length })));
  const move = (i: number, d: number) => gridMove(bounds(), i, d, cols());
  const onKey = (e: KeyboardEvent) => {
    if (e.isComposing) return;
    const step: Record<string, number> = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: cols(), ArrowUp: -cols() };
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      p.onClose(true);
    } else if (e.target instanceof Element && e.target.closest(".ep-tabs")) {
      const list = tabs();
      const i = list.findIndex((t) => t.key === current());
      const next = e.key === "Home" ? 0 : e.key === "End" ? list.length - 1
        : e.key === "ArrowRight" ? (i + 1) % list.length : e.key === "ArrowLeft" ? (i + list.length - 1) % list.length : -1;
      if (next >= 0) {
        e.preventDefault();
        switchTab(list[next].key);
        root.querySelectorAll<HTMLElement>(".ep-tabs [role=tab]")[next]?.focus();
      }
    } else if (e.key in step && (e.target === input || (e.target instanceof Element && e.target.closest(".ep-cell")))) {
      if (e.target === input && (e.key === "ArrowLeft" || e.key === "ArrowRight") && query()) return;
      e.preventDefault();
      focusCell(move(active(), step[e.key]));
    } else if (e.key === "Enter" && (e.target === input || (e.target instanceof Element && e.target.closest(".ep-cell")))) {
      const index = e.target instanceof HTMLElement && e.target.dataset.i !== undefined ? Number(e.target.dataset.i) : active();
      const x = flat()[index];
      if (x) {
        e.preventDefault();
        choose(x);
      }
    }
  };

  const cell = (x: Pick, i: number) => {
    const reason = why(x);
    const label = x.name;
    return (
      <button type="button" class="ep-cell" classList={{ active: active() === i, off: Boolean(reason) }} data-i={i}
        data-tip={label} aria-label={label} aria-disabled={Boolean(reason)} tabIndex={active() === i ? 0 : -1}
        onFocus={() => setActive(i)}
        onMouseEnter={() => setActive(i)} onClick={() => choose(x)}>
        <Glyph pick={x} size={26} />
      </button>
    );
  };
  const offsets = createMemo(() => {
    let n = 0;
    return sections().map((s) => {
      const o = n;
      n += s.items.length;
      return o;
    });
  });

  return (
    <div ref={root} class={`emoji-picker ${p.class ?? ""}`} style={p.style} role="dialog" aria-label="表情" onKeyDown={onKey}>
      <div class="ep-search">
        <Search size={16} />
        <input ref={input} value={query()} placeholder="搜索表情" aria-label="搜索表情" onInput={(e) => (setQuery(e.currentTarget.value), setActive(0), body.scrollTop = 0)} />
      </div>
      <div ref={body} class="ep-body" style={{ "--ep-cell": `${CELL}px`, "--ep-cols": String(cols()) }}>
        <Show when={emoji.status === "failed"}>
          <div class="ep-note">自定义表情加载失败 <button class="retry" onClick={() => void ensureEmojis(true)}>重试</button></div>
        </Show>
        <Show when={emoji.personalFailed}><div class="ep-note">个人表情加载失败</div></Show>
        <Show when={emoji.unicodeStatus === "failed"}>
          <div class="ep-note">表情数据加载失败 <button class="retry" onClick={() => void ensureEmojis(true)}>重试</button></div>
        </Show>
        <Show when={results()} fallback={
          <>
            <For each={sections()}>
              {(s, si) => (
                <section data-sec={s.key}>
                  <h4>{s.title}</h4>
                  <div class="ep-grid"><For each={s.items}>{(x, i) => cell(x, offsets()[si()] + i())}</For></div>
                </section>
              )}
            </For>
            <Show when={current() === "personal" && emoji.status === "ready" && !emoji.personal.length && !emoji.personalFailed}>
              <div class="ep-note">还没有个人表情</div>
            </Show>
            <Show when={emoji.status === "loading" || emoji.unicodeStatus === "loading"}><div class="ep-note">加载中</div></Show>
          </>
        }>
          {(r) => (
            <Show when={r().length} fallback={<div class="ep-note">没有找到相关表情</div>}>
              <div class="ep-grid"><For each={r()}>{(x, i) => cell(x, i())}</For></div>
            </Show>
          )}
        </Show>
      </div>
      <Show when={!results()}>
        <nav class="ep-tabs" role="tablist" aria-label="表情分类">
          <For each={tabs()}>
            {(t) => (
              <button type="button" role="tab" class="icon-btn" classList={{ on: current() === t.key }} aria-selected={current() === t.key}
                data-tip={t.title} aria-label={t.title} tabIndex={current() === t.key ? 0 : -1} onClick={() => switchTab(t.key)}>
                {t.key === "recent" ? <Clock size={18} /> : t.key === "personal" ? <User size={18} />
                  : <GuildIcon name={t.guild!.name} icon={t.guild!.icon} size={22} />}
                <Show when={t.locked}><span class="ep-lock"><Lock size={10} stroke-width={2.5} /></span></Show>
              </button>
            )}
          </For>
        </nav>
      </Show>
    </div>
  );
}

