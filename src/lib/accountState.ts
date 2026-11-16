import { api } from "./api";

export type AccountKey = "emojiRecent" | "openFolders" | "peerVolumes" | "peerDenoise" | "shareVolumes" | "shareBeforeMute" | "shareAudio" | "stageCollapsed";

const legacyKey: Partial<Record<AccountKey, (me: string) => string>> = {
  emojiRecent: (me) => `cdapp.emoji.recent.${me}`,
  openFolders: (me) => `cdapp.folders.open.${me}`,
};

type Account = {
  local: Partial<Record<AccountKey, unknown>>;
  state?: Record<string, unknown>;
  initial?: Record<string, unknown>;
  loading?: Promise<Record<string, unknown>>;
};
const cache = new Map<string, Account>();
const saving = new Map<string, Map<AccountKey, Promise<void>>>();

function account(me: string): Account {
  let entry = cache.get(me);
  if (!entry) {
    entry = { local: {} };
    cache.set(me, entry);
  }
  return entry;
}

function persist(me: string, key: AccountKey, value: unknown): Promise<void> {
  let queue = saving.get(me);
  if (!queue) {
    queue = new Map();
    saving.set(me, queue);
  }
  const previous = queue.get(key);
  const send = () => api.setAccountState(me, key, value);
  const pending = previous ? previous.catch(() => {}).then(send) : send();
  queue.set(key, pending);
  const finish = () => {
    if (queue.get(key) === pending) queue.delete(key);
    if (queue.size === 0 && saving.get(me) === queue) saving.delete(me);
  };
  void pending.then(finish, finish);
  return pending;
}

function readLegacy(key: AccountKey, me: string): { name: string; raw: string; value: unknown } | undefined {
  try {
    const ls = globalThis.localStorage;
    const name = legacyKey[key]?.(me);
    if (!name) return undefined;
    const raw = ls?.getItem(name);
    if (raw == null) return undefined;
    return { name, raw, value: JSON.parse(raw) };
  } catch {
    return undefined;
  }
}

async function load(me: string, entry: Account): Promise<Record<string, unknown>> {
  let state: Record<string, unknown>;
  try {
    state = (await api.accountState(me)) ?? {};
  } catch {
    entry.state = { ...entry.local };
    return entry.state;
  }
  entry.initial = { ...state };
  const migrating = new Map<AccountKey, NonNullable<ReturnType<typeof readLegacy>>>();
  for (const key of Object.keys(legacyKey) as AccountKey[]) {
    if (key in state) continue;
    const legacy = readLegacy(key, me);
    if (legacy === undefined) continue;
    entry.initial[key] = legacy.value;
    migrating.set(key, legacy);
  }
  Object.assign(state, entry.initial, entry.local);
  entry.state = state;
  for (const [key, legacy] of migrating) {
    if (cache.get(me) !== entry) break;
    if (key in entry.local) continue;
    try {
      await persist(me, key, legacy.value);
      const ls = globalThis.localStorage;
      if (cache.get(me) === entry && ls?.getItem(legacy.name) === legacy.raw) ls.removeItem(legacy.name);
    } catch {}
  }
  return state;
}

export async function readAccount(me: string, key: AccountKey, options?: { initial?: boolean }): Promise<unknown> {
  const entry = account(me);
  entry.loading ??= load(me, entry);
  const state = await entry.loading;
  return (options?.initial ? entry.initial ?? state : state)[key];
}

export function writeAccount(me: string, key: AccountKey, value: unknown) {
  const entry = account(me);
  entry.local[key] = value;
  if (entry.state) entry.state[key] = value;
  const legacy = entry.initial ? readLegacy(key, me) : undefined;
  void persist(me, key, value).then(() => {
    if (!legacy || cache.get(me) !== entry) return;
    try {
      const ls = globalThis.localStorage;
      if (ls?.getItem(legacy.name) === legacy.raw) ls.removeItem(legacy.name);
    } catch {}
  }, () => {});
}

export function forgetAccountCache() {
  cache.clear();
}
