import { Show, createEffect, createRenderEffect, createSignal, on, onCleanup, onMount, type JSX } from "solid-js";

export type CollapsePhase = "open" | "closed" | "opening" | "closing";

export function prefersReducedMotion(): boolean {
  return (
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
}

export default function Collapse(p: {
  open: boolean;
  class?: string;
  innerClass?: string;
  duration?: number;
  unmountOnClose?: boolean;
  fade?: boolean;
  trackHeight?: boolean;
  resizeKey?: unknown;
  onPhaseChange?: (phase: CollapsePhase) => void;
  children: JSX.Element;
}) {
  let root!: HTMLDivElement;
  let inner!: HTMLDivElement;
  const duration = () => p.duration ?? 220;
  const unmountOnClose = () => p.unmountOnClose !== false;
  const fade = () => p.fade !== false;
  const [phase, setPhase] = createSignal<CollapsePhase>(p.open ? "open" : "closed");
  const [active, setActive] = createSignal<boolean>(p.open);
  const [mounted, setMounted] = createSignal<boolean>(p.open || !unmountOnClose());

  let gen = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let onEnd: ((e: TransitionEvent) => void) | undefined;
  let lastHeight = 0;
  let openingPending = false;
  let targetHeight: number | null = null;

  const setPhaseTracked = (next: CollapsePhase) => {
    setPhase(next);
    p.onPhaseChange?.(next);
  };

  const clearPending = () => {
    if (timer !== undefined) {
      clearTimeout(timer);
      timer = undefined;
    }
    if (onEnd && root) {
      root.removeEventListener("transitionend", onEnd);
      onEnd = undefined;
    }
    openingPending = false;
    targetHeight = null;
  };

  const clearStyles = () => {
    if (!root) return;
    root.style.height = "";
    root.style.opacity = "";
    root.style.transition = "";
  };

  const measureInner = () => {
    if (!inner) return 0;
    const prev = inner.style.height;
    inner.style.height = "auto";
    const h = inner.getBoundingClientRect().height;
    inner.style.height = prev;
    return h;
  };

  const watchEnd = (myGen: number, done: () => void) => {
    const finish = () => {
      if (myGen !== gen) return;
      clearPending();
      done();
    };
    onEnd = (e: TransitionEvent) => {
      if (e.target !== root || e.propertyName !== "height") return;
      finish();
    };
    root.addEventListener("transitionend", onEnd);
    timer = setTimeout(finish, duration() + 80);
  };

  const finishOpen = () => {
    clearStyles();
    setActive(true);
    setPhaseTracked("open");
    lastHeight = measureInner();
  };

  const finishClose = () => {
    clearStyles();
    setActive(false);
    setPhaseTracked("closed");
    if (unmountOnClose()) setMounted(false);
  };

  onMount(() => {
    p.onPhaseChange?.(phase());
    if (p.open) lastHeight = measureInner();
    if ((p.trackHeight || p.resizeKey !== undefined) && typeof ResizeObserver !== "undefined" && inner) {
      const ro = new ResizeObserver(() => {
        if (phase() === "open") {
          const h = measureInner();
          if (h > 0) lastHeight = h;
        }
      });
      ro.observe(inner);
      onCleanup(() => ro.disconnect());
    }
  });

  onCleanup(() => {
    gen++;
    clearPending();
  });

  createEffect(
    on(
      () => p.open,
      (open) => {
        if (!root) return;
        const myGen = ++gen;
        clearPending();
        if (prefersReducedMotion()) {
          clearStyles();
          if (open) {
            setMounted(true);
            setActive(true);
            setPhaseTracked("open");
            queueMicrotask(() => {
              if (myGen === gen) lastHeight = measureInner();
            });
          } else {
            setActive(false);
            setPhaseTracked("closed");
            if (unmountOnClose()) setMounted(false);
          }
          return;
        }

        if (open) {
          const fromH = root.getBoundingClientRect().height;
          const fromOpacity = fromH > 0.5 ? getComputedStyle(root).opacity || "0" : "0";
          root.style.transition = "none";
          root.style.height = `${fromH}px`;
          if (fade()) root.style.opacity = fromOpacity;
          setMounted(true);
          setPhaseTracked("opening");
          openingPending = true;
          queueMicrotask(() => {
            if (myGen !== gen || !root || !inner) return;
            openingPending = false;
            const toH = measureInner();
            if (toH <= 0.5 && fromH <= 0.5) {
              finishOpen();
              return;
            }
            if (Math.abs(toH - fromH) <= 0.5) {
              finishOpen();
              return;
            }
            void root.offsetHeight;
            targetHeight = toH;
            setActive(true);
            root.style.transition = "";
            root.style.height = `${toH}px`;
            if (fade()) root.style.opacity = "1";
            watchEnd(myGen, finishOpen);
          });
          return;
        }

        const liveH = root.getBoundingClientRect().height;
        const fromH = phase() === "open" && lastHeight > liveH + 1 ? lastHeight : liveH;
        if (fromH <= 0.5) {
          finishClose();
          return;
        }
        const fromOpacity = getComputedStyle(root).opacity || "1";
        setPhaseTracked("closing");
        root.style.transition = "none";
        root.style.height = `${fromH}px`;
        if (fade()) root.style.opacity = fromOpacity;
        void root.offsetHeight;
        targetHeight = 0;
        setActive(false);
        root.style.transition = "";
        root.style.height = "0px";
        if (fade()) root.style.opacity = "0";
        watchEnd(myGen, finishClose);
      },
      { defer: true },
    ),
  );

  createEffect(
    on(
      () => p.resizeKey,
      () => {
        if (!p.open || !root || !inner || openingPending) return;
        const toH = measureInner();
        if (prefersReducedMotion()) {
          if (toH > 0) lastHeight = toH;
          return;
        }
        if (targetHeight !== null && Math.abs(toH - targetHeight) <= 1) return;
        const fromH = phase() === "open" ? lastHeight : root.getBoundingClientRect().height;
        if (fromH <= 0.5 || toH <= 0.5 || Math.abs(toH - fromH) <= 1) {
          if (phase() === "open" && toH > 0) lastHeight = toH;
          return;
        }
        const myGen = ++gen;
        clearPending();
        setPhaseTracked("opening");
        root.style.transition = "none";
        root.style.height = `${fromH}px`;
        if (fade()) root.style.opacity = "1";
        void root.offsetHeight;
        targetHeight = toH;
        root.style.transition = "";
        root.style.height = `${toH}px`;
        watchEnd(myGen, finishOpen);
      },
      { defer: true },
    ),
  );

  const inert = () => phase() === "closed" || phase() === "closing";

  const syncInert = (off: boolean) => {
    if (!root) return;
    root.inert = off;
    if (off && document.activeElement instanceof HTMLElement && root.contains(document.activeElement)) {
      document.activeElement.blur();
    }
  };

  createRenderEffect(() => syncInert(inert()));
  createEffect(() => syncInert(inert()));

  return (
    <div
      ref={root}
      class={`collapse is-${phase()} ${active() ? "is-active" : ""} ${fade() ? "collapse-fade" : ""} ${p.class ?? ""}`}
      style={{ "--collapse-dur": `${duration()}ms` }}
      aria-hidden={inert() ? "true" : undefined}
    >
      <div ref={inner} class={`collapse-inner ${p.innerClass ?? ""}`}>
        <Show when={mounted()}>{p.children}</Show>
      </div>
    </div>
  );
}
