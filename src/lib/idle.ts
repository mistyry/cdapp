export const IDLE_MS = 2500;

export function idleTimer(ms: number, onIdle: (idle: boolean) => void, busy: () => boolean) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const arm = () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      timer = undefined;
      if (busy()) arm();
      else onIdle(true);
    }, ms);
  };
  return {
    poke() {
      onIdle(false);
      arm();
    },
    stop() {
      clearTimeout(timer);
      timer = undefined;
      onIdle(false);
    },
  };
}
