import { Show, createEffect, createRenderEffect, createSignal, on, onCleanup, type JSX } from "solid-js";
import { prefersReducedMotion, type CollapsePhase } from "../common/Collapse";

export default function MembersSlot(p: {
  open: boolean;
  children: JSX.Element;
}) {
  let slot!: HTMLDivElement;
  const [phase, setPhase] = createSignal<CollapsePhase>(p.open ? "open" : "closed");
  const [mounted, setMounted] = createSignal<boolean>(p.open);

  let gen = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let onEnd: ((e: TransitionEvent) => void) | undefined;

  const clearPending = () => {
    if (timer !== undefined) {
      clearTimeout(timer);
      timer = undefined;
    }
    if (onEnd && slot) {
      slot.removeEventListener("transitionend", onEnd);
      onEnd = undefined;
    }
  };

  onCleanup(() => {
    gen++;
    clearPending();
  });

  createEffect(
    on(
      () => p.open,
      (open) => {
        const myGen = ++gen;
        clearPending();
        if (!slot || prefersReducedMotion()) {
          setMounted(open);
          setPhase(open ? "open" : "closed");
          return;
        }
        const finish = () => {
          if (myGen !== gen) return;
          clearPending();
          setPhase(open ? "open" : "closed");
          if (!open) setMounted(false);
        };
        if (open) {
          setMounted(true);
          setPhase("opening");
        } else {
          setPhase("closing");
        }
        onEnd = (e: TransitionEvent) => {
          if (e.target !== slot || e.propertyName !== "width") return;
          finish();
        };
        slot.addEventListener("transitionend", onEnd);
        timer = setTimeout(finish, 280);
      },
      { defer: true },
    ),
  );

  const inert = () => phase() === "closed" || phase() === "closing";

  const syncInert = (off: boolean) => {
    if (!slot) return;
    slot.inert = off;
    if (off && document.activeElement instanceof HTMLElement && slot.contains(document.activeElement)) {
      document.activeElement.blur();
    }
  };

  createRenderEffect(() => syncInert(inert()));
  createEffect(() => syncInert(inert()));

  return (
    <div
      ref={slot}
      class={`members-slot is-${phase()}`}
      aria-hidden={inert() ? "true" : undefined}
    >
      <Show when={mounted()}>{p.children}</Show>
    </div>
  );
}
