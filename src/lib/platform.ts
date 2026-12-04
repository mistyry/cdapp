export type Platform = "macos" | "windows" | "linux" | "other";

export function platformOf(ua: string): Platform {
  if (ua.includes("Macintosh")) return "macos";
  if (ua.includes("Windows")) return "windows";
  if (ua.includes("Linux")) return "linux";
  return "other";
}

export const platform: Platform = typeof navigator === "undefined" ? "other" : platformOf(navigator.userAgent);
export const isMac = platform === "macos";
export const isWindows = platform === "windows";

export function prefersReducedTransparency(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return false;
  return (
    Boolean(window.matchMedia("(prefers-reduced-transparency: reduce)")?.matches) ||
    Boolean(window.matchMedia("(forced-colors: active)")?.matches)
  );
}

export async function hasBackdrop(p: Platform = platform): Promise<boolean> {
  if (prefersReducedTransparency()) return false;
  if (p === "macos") return true;
  if (p !== "windows") return false;
  const data = (navigator as Navigator & { userAgentData?: { getHighEntropyValues(h: string[]): Promise<{ platformVersion?: string }> } }).userAgentData;
  try {
    const v = (await data?.getHighEntropyValues(["platformVersion"]))?.platformVersion;
    return Number.parseInt(v ?? "", 10) >= 13;
  } catch {
    return false;
  }
}

export function applyBackdrop(supported: boolean): boolean {
  const active = supported && !prefersReducedTransparency();
  if (typeof document !== "undefined") {
    if (active) document.documentElement.dataset.backdrop = "";
    else delete document.documentElement.dataset.backdrop;
  }
  return active;
}

export function watchReducedTransparency(onChange: () => void): () => void {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") return () => {};
  const queries = [
    window.matchMedia("(prefers-reduced-transparency: reduce)"),
    window.matchMedia("(forced-colors: active)"),
  ].filter((q): q is MediaQueryList => Boolean(q) && typeof q.addEventListener === "function");
  for (const q of queries) q.addEventListener("change", onChange);
  return () => {
    for (const q of queries) q.removeEventListener("change", onChange);
  };
}

export const dragAttr = (inset: boolean, v: "" | "deep") => (inset ? v : undefined);
