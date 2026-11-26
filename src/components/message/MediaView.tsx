import { For, Match, Show, Switch, createEffect, createSignal, on, onCleanup, type JSX } from "solid-js";
import Play from "lucide-solid/icons/play";
import { durationText, renderItemMessage, safeHttpsUrl, safeImageUrl, sizeText, type CardSize, type ItemMeta } from "../../lib/content";
import { safeUrl } from "../../lib/kmarkdown";
import { fitCardImageSize, fitImageSize, fitStickerSize, fitVideoSize, resolveMediaSize, type MediaSize } from "../../lib/mediaSize";
import { openChannelMedia } from "../../stores/mediaViewer";
import { names, session } from "../../stores/session";
import { currentMsgKey } from "../../stores/ui";
import AudioBar from "./AudioBar";
import { open } from "./Kmd";

export function Picture(p: {
  src: string;
  alt?: string;
  name?: string;
  size?: number;
  sticker?: boolean;
  width?: number;
  height?: number;
  cardSize?: CardSize;
  class?: string;
  msgId?: string;
  slot?: string;
}) {
  const [broken, setBroken] = createSignal(false);
  const [natural, setNatural] = createSignal<MediaSize | null>(null);
  createEffect(on(() => p.src, () => {
    setBroken(false);
    setNatural(null);
  }, { defer: true }));
  const imgUrl = () => safeImageUrl(p.src);
  const linkUrl = () => safeUrl(p.src);
  const dims = () => natural() ?? resolveMediaSize(p.width, p.height, imgUrl());
  const imgStyle = (): JSX.CSSProperties | undefined => {
    const d = dims();
    if (!d) return undefined;
    const fit = p.sticker
      ? fitStickerSize(d.width, d.height, 140)
      : p.cardSize
        ? fitCardImageSize(d.width, d.height, p.cardSize)
        : fitImageSize(d.width, d.height, 600, 300);
    if (!fit) return undefined;
    return {
      width: `${fit.width}px`,
      "max-width": "100%",
      height: "auto",
      "aspect-ratio": `${d.width} / ${d.height}`,
    };
  };
  const imgCls = () => `${p.sticker ? "msg-sticker" : "msg-image"}${p.class ? ` ${p.class}` : ""}`;
  const btnCls = () => {
    const kmd = p.class?.includes("kmd-img") || p.class?.includes("kmd-sticker");
    return `msg-image-btn${p.sticker ? " is-sticker" : ""}${kmd ? " kmd-media-btn" : ""}`;
  };
  const openViewer = (e: MouseEvent) => {
    const src = imgUrl();
    if (!src) return;
    const d = dims();
    const list = session.messages[currentMsgKey()] ?? [];
    openChannelMedia(list, {
      msgId: p.msgId,
      slot: p.slot,
      trigger: e.currentTarget instanceof HTMLElement ? e.currentTarget : null,
      fallback: {
        kind: "image",
        src,
        alt: p.alt,
        name: p.name ?? p.alt,
        size: p.size,
        width: d?.width,
        height: d?.height,
        linkUrl: linkUrl() ?? src,
        msgId: p.msgId,
        slot: p.slot,
      },
    });
  };
  const bindImg = (el: HTMLImageElement) => {
    if (el.complete && el.naturalWidth > 0 && el.naturalHeight > 0) {
      setNatural({ width: el.naturalWidth, height: el.naturalHeight });
    }
  };
  return (
    <Show when={imgUrl() && !broken()} fallback={
      <div class="msg-broken">
        {p.sticker ? "[贴纸]" : "图片无法显示"}
        <Show when={linkUrl()}>{(u) => <a class="link" href={u()} rel="noopener noreferrer" target="_blank" onClick={(e) => open(e, u())}>打开原图</a>}</Show>
      </div>
    }>
      <button
        type="button"
        class={btnCls()}
        aria-label={p.sticker ? "查看贴纸" : "查看图片"}
        onClick={openViewer}
      >
        <img
          ref={bindImg}
          class={imgCls()}
          src={imgUrl()!}
          alt={p.alt ?? ""}
          style={imgStyle()}
          loading="lazy"
          referrerPolicy="no-referrer"
          onLoad={(e) => {
            const el = e.currentTarget;
            if (el.naturalWidth > 0 && el.naturalHeight > 0) {
              setNatural({ width: el.naturalWidth, height: el.naturalHeight });
            }
          }}
          onError={() => setBroken(true)}
        />
      </button>
    </Show>
  );
}

export function VideoPlayer(p: {
  url?: string | null;
  poster?: string | null;
  name?: string;
  size?: number;
  duration?: number;
  width?: number;
  height?: number;
  cardSize?: CardSize;
  msgId?: string;
  slot?: string;
}) {
  let videoEl: HTMLVideoElement | undefined;
  const [failed, setFailed] = createSignal(false);
  const [metaDuration, setMetaDuration] = createSignal<number | undefined>(undefined);
  const [videoDims, setVideoDims] = createSignal<MediaSize | null>(null);
  createEffect(on(() => p.url, () => {
    setFailed(false);
    setMetaDuration(undefined);
    setVideoDims(null);
  }, { defer: true }));
  onCleanup(() => {
    if (videoEl) {
      videoEl.pause();
      videoEl.removeAttribute("src");
      videoEl.load();
    }
  });
  const playUrl = () => safeHttpsUrl(p.url);
  const linkUrl = () => (p.url ? safeUrl(p.url) : null);
  const poster = () => safeImageUrl(p.poster);
  const durSec = () => metaDuration() ?? (p.duration && p.duration > 0 ? p.duration : undefined);
  const dur = () => {
    const d = durSec();
    return d ? durationText(d) : "";
  };
  const dims = (): MediaSize | null => {
    const vd = videoDims();
    if (vd) return vd;
    if (p.width && p.height && p.width > 0 && p.height > 0) return { width: p.width, height: p.height };
    return null;
  };
  const boxStyle = (): JSX.CSSProperties => {
    const d = dims();
    if (d) {
      const limit = p.cardSize ? (p.cardSize === "sm" ? 276 : 436) : 400;
      const maxW = p.cardSize ? limit : 600;
      const fit = fitVideoSize(d.width, d.height, limit, maxW, 300);
      if (fit) {
        return {
          width: `${fit.width}px`,
          "max-width": "100%",
          "aspect-ratio": `${d.width} / ${d.height}`,
        };
      }
    }
    const fallbackW = p.cardSize === "sm" ? 252 : 320;
    return {
      width: `${fallbackW}px`,
      "max-width": "100%",
      "aspect-ratio": "16 / 9",
    };
  };
  const openViewer = (e: MouseEvent) => {
    const src = playUrl();
    if (!src) return;
    const d = dims();
    const list = session.messages[currentMsgKey()] ?? [];
    openChannelMedia(list, {
      msgId: p.msgId,
      slot: p.slot,
      trigger: e.currentTarget instanceof HTMLElement ? e.currentTarget : null,
      fallback: {
        kind: "video",
        src,
        poster: poster(),
        name: p.name,
        size: p.size,
        width: d?.width,
        height: d?.height,
        duration: durSec(),
        linkUrl: linkUrl() ?? src,
        msgId: p.msgId,
        slot: p.slot,
      },
    });
  };
  return (
    <Show when={playUrl() && !failed()} fallback={
      <div class="msg-file">
        {"[视频] "}
        <Show when={linkUrl()} fallback={<span>{p.name || "视频"}</span>}>
          {(u) => <a class="link" href={u()} rel="noopener noreferrer" target="_blank" onClick={(e) => open(e, u())}>{p.name || "打开视频"}</a>}
        </Show>
        <Show when={dur()}><span class="size">{dur()}</span></Show>
        <Show when={p.size}><span class="size">{sizeText(p.size!)}</span></Show>
      </div>
    }>
      <div class={`msg-media msg-media-video ${p.cardSize ? "in-card" : ""}`}>
        <div class="msg-video-box" style={boxStyle()}>
          <button
            type="button"
            class="msg-video-trigger"
            aria-label="播放视频"
            onClick={openViewer}
          >
            <video
              ref={videoEl}
              class="msg-video"
              preload="metadata"
              muted
              playsinline
              src={playUrl()!}
              poster={poster() ?? undefined}
              onLoadedMetadata={(e) => {
                const v = e.currentTarget;
                if (Number.isFinite(v.duration) && v.duration > 0) setMetaDuration(v.duration);
                if (v.videoWidth > 0 && v.videoHeight > 0) setVideoDims({ width: v.videoWidth, height: v.videoHeight });
              }}
              onError={() => setFailed(true)}
            />
            <span class="msg-video-play" aria-hidden="true">
              <Play size={22} fill="currentColor" />
            </span>
          </button>
        </div>
        <Show when={p.name || dur() || p.size || linkUrl()}>
          <div class="msg-media-meta">
            <Show when={p.name}><span class="msg-media-name">{p.name}</span></Show>
            <Show when={dur()}><span class="size">{dur()}</span></Show>
            <Show when={p.size}><span class="size">{sizeText(p.size!)}</span></Show>
            <Show when={linkUrl()}>
              {(u) => (
                <a class="link" href={u()} rel="noopener noreferrer" target="_blank" onClick={(e) => open(e, u())}>
                  打开视频
                </a>
              )}
            </Show>
          </div>
        </Show>
      </div>
    </Show>
  );
}

export function AudioPlayer(p: { url?: string | null; name?: string; size?: number; duration?: number }) {
  return <AudioBar url={p.url} name={p.name} size={p.size} duration={p.duration} />;
}

function ItemIcon(p: { src: string; alt: string }) {
  const [broken, setBroken] = createSignal(false);
  createEffect(on(() => p.src, () => setBroken(false), { defer: true }));
  return (
    <Show when={!broken()}>
      <img class="msg-item-icon" src={p.src} alt={p.alt} loading="lazy" referrerPolicy="no-referrer" onError={() => setBroken(true)} />
    </Show>
  );
}

export function ItemView(p: { content: string; item?: ItemMeta; authorName?: string }) {
  const segs = () => renderItemMessage(p.content, p.item, session.me?.id, names, p.authorName);
  return (
    <div class="msg-item">
      <For each={segs()}>
        {(seg) => (
          <Switch>
            <Match when={seg.t === "text" && seg}>{(x) => x().v}</Match>
            <Match when={seg.t === "user" && seg}>{(x) => <span class="msg-item-user">{x().name}</span>}</Match>
            <Match when={seg.t === "item" && seg}>
              {(x) => (
                <span class="msg-item-badge">
                  <Show when={x().icon}>{(src) => <ItemIcon src={src()} alt={x().label} />}</Show>
                  <span>{x().label}</span>
                </span>
              )}
            </Match>
          </Switch>
        )}
      </For>
    </div>
  );
}

export function InteractView(p: { imgs: string[]; fallback: JSX.Element }) {
  const [failed, setFailed] = createSignal(0);
  createEffect(on(() => p.imgs, () => setFailed(0), { defer: true }));
  const allBroken = () => failed() >= p.imgs.length;
  return (
    <Show when={!allBroken()} fallback={p.fallback}>
      <div class="msg-interact">
        <For each={p.imgs}>
          {(src) => (
            <img class="msg-interact-img" src={src} alt="互动表情结果" loading="lazy" referrerPolicy="no-referrer"
              onError={(e) => { e.currentTarget.style.display = "none"; setFailed((n) => n + 1); }} />
          )}
        </For>
      </div>
    </Show>
  );
}
