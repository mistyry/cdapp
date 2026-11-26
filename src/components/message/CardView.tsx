import { For, Match, Show, Switch, createEffect, createMemo, createSignal, on, onCleanup } from "solid-js";
import {
  formatCountdown, parseCards, sizeText,
  type CardButton, type CardImage, type CardPart, type CardSize, type CardText,
} from "../../lib/content";
import { safeUrl } from "../../lib/kmarkdown";
import { openChannelMedia } from "../../stores/mediaViewer";
import { session } from "../../stores/session";
import { currentMsgKey } from "../../stores/ui";
import AudioBar from "./AudioBar";
import Kmd, { KmdInline, open } from "./Kmd";
import { Picture, VideoPlayer } from "./MediaView";

function CardTextView(p: { text: CardText }) {
  return <Show when={p.text.kmd} fallback={<div class="kmd-p">{p.text.v}</div>}><Kmd text={p.text.v} jumbo={false} /></Show>;
}

function CardThumb(p: { img: CardImage; msgId?: string; slot?: string }) {
  const [broken, setBroken] = createSignal(false);
  createEffect(on(() => p.img.src, () => setBroken(false), { defer: true }));
  const openThumb = (e: MouseEvent) => {
    const list = session.messages[currentMsgKey()] ?? [];
    openChannelMedia(list, {
      msgId: p.msgId,
      slot: p.slot,
      trigger: e.currentTarget instanceof HTMLElement ? e.currentTarget : null,
      fallback: {
        kind: "image",
        src: p.img.src,
        alt: p.img.alt || undefined,
        name: p.img.alt || undefined,
        linkUrl: safeUrl(p.img.src) ?? p.img.src,
        msgId: p.msgId,
        slot: p.slot,
      },
    });
  };
  return (
    <Show when={!broken()}>
      <button type="button" class="card-thumb-btn" aria-label="查看图片" onClick={openThumb}>
        <img
          class={`card-thumb ${p.img.size === "sm" ? "sm" : "lg"} ${p.img.circle ? "circle" : ""}`}
          src={p.img.src}
          alt={p.img.alt}
          loading="lazy"
          referrerPolicy="no-referrer"
          onError={() => setBroken(true)}
        />
      </button>
    </Show>
  );
}

function CardContextIcon(p: { src: string; alt: string }) {
  const [broken, setBroken] = createSignal(false);
  createEffect(on(() => p.src, () => setBroken(false), { defer: true }));
  return (
    <Show when={!broken()}>
      <img class="card-ctx-img" src={p.src} alt={p.alt} loading="lazy" referrerPolicy="no-referrer" onError={() => setBroken(true)} />
    </Show>
  );
}

function CardImageCell(p: { src: string; alt: string; msgId?: string; slot?: string }) {
  const [broken, setBroken] = createSignal(false);
  createEffect(on(() => p.src, () => setBroken(false), { defer: true }));
  const openCell = (e: MouseEvent) => {
    const list = session.messages[currentMsgKey()] ?? [];
    openChannelMedia(list, {
      msgId: p.msgId,
      slot: p.slot,
      trigger: e.currentTarget instanceof HTMLElement ? e.currentTarget : null,
      fallback: {
        kind: "image",
        src: p.src,
        alt: p.alt || undefined,
        name: p.alt || undefined,
        linkUrl: safeUrl(p.src) ?? p.src,
        msgId: p.msgId,
        slot: p.slot,
      },
    });
  };
  return (
    <Show when={!broken()} fallback={<div class="card-img-cell broken">图片无法显示</div>}>
      <button type="button" class="card-img-cell" aria-label="查看图片" onClick={openCell}>
        <img src={p.src} alt={p.alt} loading="lazy" referrerPolicy="no-referrer" onError={() => setBroken(true)} />
      </button>
    </Show>
  );
}

function CardImageGroup(p: { images: { src: string; alt: string }[]; msgId?: string; slotPrefix: string }) {
  const cols = () => {
    const n = p.images.length;
    if (n <= 1) return 1;
    if (n === 2 || n === 4) return 2;
    return 3;
  };
  return (
    <div class={`card-img-grid cols-${cols()}`}>
      <For each={p.images}>
        {(img, idx) => (
          <CardImageCell src={img.src} alt={img.alt} msgId={p.msgId} slot={`${p.slotPrefix}-${idx()}`} />
        )}
      </For>
    </div>
  );
}

function CardButtonView(p: { btn: CardButton }) {
  const cls = () => `card-btn card-btn-${p.btn.theme}`;
  const label = () => <Show when={p.btn.kmd} fallback={p.btn.text}><KmdInline text={p.btn.text} /></Show>;
  return (
    <Show
      when={p.btn.click === "link" && p.btn.url}
      fallback={
        <button type="button" class={cls()} disabled data-tip="暂不支持交互" aria-description="暂不支持交互">
          {label()}
        </button>
      }
    >
      {(u) => (
        <a class={cls()} href={u()} rel="noopener noreferrer" target="_blank" onClick={(e) => open(e, u())}>
          {label()}
        </a>
      )}
    </Show>
  );
}

function CardCountdown(p: { mode: "day" | "hour" | "second"; endTime: number }) {
  const [now, setNow] = createSignal(Date.now());
  createEffect(() => {
    const end = p.endTime;
    const mode = p.mode;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const tick = () => {
      const cur = Date.now();
      setNow(cur);
      const left = end - cur;
      if (left <= 0) return;
      const delay = mode === "day" && left > 3_600_000 ? Math.min(30_000, left - 3_600_000) : 1_000;
      timer = setTimeout(tick, Math.max(50, delay));
    };
    tick();
    onCleanup(() => clearTimeout(timer));
  });
  const endTip = () => new Date(p.endTime).toLocaleString();
  const ended = () => p.endTime <= now();
  return (
    <div class={`card-countdown ${ended() ? "ended" : ""}`} data-tip={endTip()}>
      <span>{formatCountdown(p.mode, p.endTime, now())}</span>
    </div>
  );
}

function CardAudioView(p: { part: Extract<CardPart, { t: "audio" }> }) {
  const [coverBroken, setCoverBroken] = createSignal(false);
  createEffect(on(() => p.part.cover, () => setCoverBroken(false), { defer: true }));
  return (
    <div class="card-audio">
      <div class="card-audio-head">
        <Show when={p.part.cover && !coverBroken()}>
          <img class="card-audio-cover" src={p.part.cover!} alt="" loading="lazy" referrerPolicy="no-referrer" onError={() => setCoverBroken(true)} />
        </Show>
        <div class="card-audio-info">
          <div class="card-audio-title">{p.part.title || "音频"}</div>
        </div>
      </div>
      <AudioBar
        compact
        url={p.part.playUrl}
        linkUrl={p.part.src}
        name={p.part.title}
        duration={p.part.duration}
      />
    </div>
  );
}

function CardPartView(p: { part: CardPart; cardSize: CardSize; msgId?: string; slot: string }) {
  return (
    <Switch>
      <Match when={p.part.t === "header" && p.part}>
        {(x) => <div class="card-header"><Show when={x().kmd} fallback={x().v}><Kmd text={x().v} jumbo={false} /></Show></div>}
      </Match>
      <Match when={p.part.t === "section" && p.part}>
        {(x) => (
          <div class={`card-section ${x().mode === "left" ? "left" : "right"} ${x().accessory ? "has-acc" : ""}`}>
            <Show when={x().text || x().fields}>
              <div class="card-section-body">
                <Show when={x().text}>{(t) => <CardTextView text={t()} />}</Show>
                <Show when={x().fields}>
                  {(f) => (
                    <div class={`card-cols card-cols-${f().cols}`}>
                      <For each={f().items}>{(item) => <div class="card-col"><CardTextView text={item} /></div>}</For>
                    </div>
                  )}
                </Show>
              </div>
            </Show>
            <Show when={x().accessory}>
              {(acc) => (
                <div class="card-acc">
                  <Switch>
                    <Match when={acc().t === "image" && acc()}>
                      {(img) => <CardThumb img={img() as CardImage} msgId={p.msgId} slot={`${p.slot}-acc`} />}
                    </Match>
                    <Match when={acc().t === "button" && acc()}>{(btn) => <CardButtonView btn={btn() as CardButton} />}</Match>
                  </Switch>
                </div>
              )}
            </Show>
          </div>
        )}
      </Match>
      <Match when={p.part.t === "context" && p.part}>
        {(x) => (
          <div class="card-context">
            <For each={x().items}>
              {(item) => (
                <Switch>
                  <Match when={item.t === "image" && item}>{(img) => <CardContextIcon src={img().src} alt={img().alt} />}</Match>
                  <Match when={item.t === "text" && item}>{(t) => <div class="card-ctx-text"><CardTextView text={t()} /></div>}</Match>
                </Switch>
              )}
            </For>
          </div>
        )}
      </Match>
      <Match when={p.part.t === "divider"}><hr class="card-divider" /></Match>
      <Match when={p.part.t === "image" && p.part}>
        {(x) => <Picture src={x().src} alt={x().alt} cardSize={p.cardSize} msgId={p.msgId} slot={p.slot} />}
      </Match>
      <Match when={p.part.t === "image-group" && p.part}>
        {(x) => <CardImageGroup images={x().images} msgId={p.msgId} slotPrefix={p.slot} />}
      </Match>
      <Match when={p.part.t === "file" && p.part}>
        {(x) => (
          <div class="msg-file">
            {"[文件] "}
            <Show when={x().url} fallback={<span>{x().name || "文件"}</span>}>
              {(u) => <a class="link" href={u()} rel="noopener noreferrer" target="_blank" onClick={(e) => open(e, u())}>{x().name || "下载"}</a>}
            </Show>
            <Show when={x().size}><span class="size">{sizeText(x().size)}</span></Show>
          </div>
        )}
      </Match>
      <Match when={p.part.t === "audio" && p.part}>{(x) => <CardAudioView part={x()} />}</Match>
      <Match when={p.part.t === "video" && p.part}>
        {(x) => (
          <VideoPlayer
            url={x().playUrl ?? x().src}
            poster={x().poster}
            name={x().title}
            width={x().width}
            height={x().height}
            size={x().size}
            duration={x().duration}
            cardSize={p.cardSize}
            msgId={p.msgId}
            slot={p.slot}
          />
        )}
      </Match>
      <Match when={p.part.t === "countdown" && p.part}>{(x) => <CardCountdown mode={x().mode} endTime={x().endTime} />}</Match>
      <Match when={p.part.t === "actions" && p.part}>
        {(x) => (
          <div class="card-actions">
            <For each={x().buttons}>{(btn) => <CardButtonView btn={btn} />}</For>
          </div>
        )}
      </Match>
    </Switch>
  );
}

export default function CardView(p: { content: string; msgId?: string }) {
  const cards = createMemo(() => parseCards(p.content));
  return (
    <Show when={cards()?.length} fallback={<div class="msg-fallback">[卡片消息]</div>}>
      <For each={cards()!}>
        {(c, ci) => (
          <div
            class={`msg-card card-theme-${c.theme} card-size-${c.size}`}
            style={c.color && c.theme !== "invisible" ? { "--card-accent": c.color } : undefined}
          >
            <For each={c.parts}>
              {(part, pi) => <CardPartView part={part} cardSize={c.size} msgId={p.msgId} slot={`card-${ci()}-${pi()}`} />}
            </For>
            <Show when={c.other || !c.parts.length}><div class="msg-fallback">[卡片消息中有暂不支持显示的内容]</div></Show>
          </div>
        )}
      </For>
    </Show>
  );
}
