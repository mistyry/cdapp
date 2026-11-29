import { invoke as rawInvoke, type InvokeArgs, type InvokeOptions } from "@tauri-apps/api/core";

export { rawInvoke };
export type Raw = Record<string, any>;
export type Platform = "kook" | "oopz";
export type ErrorKind = "not_sent" | "rejected" | "uncertain" | "local" | "unauthorized" | "rate_limited";

const KINDS: ErrorKind[] = ["not_sent", "rejected", "uncertain", "local", "unauthorized", "rate_limited"];

let onUnauthorized: (message: string, gen: number) => void = () => {};
let generation: () => number = () => 0;
export const setUnauthorizedHandler = (f: (message: string, gen: number) => void, gen: () => number) => {
  onUnauthorized = f;
  generation = gen;
};

let onOopzUnauthorized: (message: string, gen: number) => void = () => {};
let oopzGeneration: () => number = () => 0;
export const setOopzUnauthorizedHandler = (f: (message: string, gen: number) => void, gen: () => number) => {
  onOopzUnauthorized = f;
  oopzGeneration = gen;
};

function appError(e: unknown): { kind: ErrorKind; message: string } | null {
  let value = e;
  if (typeof value === "string") {
    try {
      value = JSON.parse(value);
    } catch {
      return null;
    }
  }
  if (!value || typeof value !== "object") return null;
  const { kind, message } = value as Raw;
  return KINDS.includes(kind) && typeof message === "string" ? { kind, message } : null;
}

export function errorText(e: unknown): string {
  const app = appError(e);
  if (app) return app.message;
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  if (e && typeof e === "object" && typeof (e as Raw).message === "string") return (e as Raw).message;
  return "未知错误";
}

export function errorKind(e: unknown): ErrorKind {
  return appError(e)?.kind ?? "uncertain";
}

export function withOptional(base: Record<string, unknown>, extra?: Record<string, unknown>): InvokeArgs {
  if (!extra) return base;
  const out: Record<string, unknown> = { ...base };
  let changed = false;
  for (const [k, v] of Object.entries(extra)) {
    if (v !== undefined) {
      out[k] = v;
      changed = true;
    }
  }
  return changed ? out : base;
}

export async function invoke<T>(cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  const gen = generation();
  try {
    return await rawInvoke<T>(cmd, args, options);
  } catch (e) {
    if (errorKind(e) === "unauthorized") onUnauthorized(errorText(e), gen);
    throw e;
  }
}

export async function invokeOopz<T>(cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  const gen = oopzGeneration();
  try {
    return await rawInvoke<T>(cmd, args, options);
  } catch (e) {
    if (errorKind(e) === "unauthorized") onOopzUnauthorized(errorText(e), gen);
    throw e;
  }
}

export async function invokePlatform<T>(platform: Platform | undefined, cmd: string, args?: InvokeArgs, options?: InvokeOptions): Promise<T> {
  if (!platform || platform === "kook") {
    const payload = platform ? { ...args, platform } : args;
    return invoke<T>(cmd, payload, options);
  }
  return invokeOopz<T>(cmd, { ...args, platform }, options);
}
