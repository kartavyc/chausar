import { useSyncExternalStore } from "react";

/** A small value shared by the whole app and, if it has a key, remembered on this device. */
export type Store<T> = {
  get(): T;
  set(next: T | ((v: T) => T)): void;
  subscribe(f: () => void): () => void;
};

type Sync = () => void;
const windows = new WeakMap<Window, ReturnType<typeof watchWindow>>();

function watchWindow(view: Window) {
  const keys = new Map<string, Set<Sync>>();
  const refreshers = new Set<Sync>();
  const refreshAll = () => [...refreshers].forEach((sync) => sync());
  const changed = (e: StorageEvent) => {
    if (e.key === null) return refreshAll();
    const matching = keys.get(e.key);
    if (matching) [...matching].forEach((sync) => sync());
  };
  view.addEventListener("storage", changed);
  return (key: string, sync: Sync, refresh: boolean) => {
    const matching = keys.get(key) ?? new Set<Sync>();
    keys.set(key, matching);
    matching.add(sync);
    if (refresh) {
      if (!refreshers.size) {
        view.addEventListener("pageshow", refreshAll);
        view.addEventListener("focus", refreshAll);
      }
      refreshers.add(sync);
    }
    return () => {
      matching.delete(sync);
      if (!matching.size) keys.delete(key);
      if (refreshers.delete(sync) && !refreshers.size) {
        view.removeEventListener("pageshow", refreshAll);
        view.removeEventListener("focus", refreshAll);
      }
      if (!keys.size) {
        view.removeEventListener("storage", changed);
        windows.delete(view);
      }
    };
  };
}

export function store<T extends object>(key: string | null, initial: T, { refresh = false } = {}): Store<T> {
  const view = key && typeof window !== "undefined" ? window : undefined;
  let last: string | null | undefined;
  const read = (current?: T): T => {
    if (!key) return current ?? initial;
    try {
      const raw = localStorage.getItem(key);
      if (current && raw === last) return current;
      last = raw;
      return { ...initial, ...(JSON.parse(raw ?? "{}") as Partial<T>) };
    } catch {
      return current ?? initial;
    }
  };
  let value = read();
  const listeners = new Set<() => void>();
  const tell = () => listeners.forEach((l) => l());
  let stop: (() => void) | undefined;
  const sync = () => {
    const updated = refresh ? read(value) : read();
    if (updated === value) return;
    value = updated;
    tell();
  };
  return {
    get() {
      // An idle store can miss changes. Keep the same React snapshot while the saved value is unchanged.
      if (view && !listeners.size) value = read(value);
      return value;
    },
    set(next) {
      // A window can edit its own preferences before another window's storage event arrives.
      if (refresh || (view && !listeners.size)) value = read(value);
      value = typeof next === "function" ? next(value) : next;
      if (key) {
        try {
          const raw = JSON.stringify(value);
          localStorage.setItem(key, raw);
          last = raw;
        } catch {
          // Private windows may refuse storage; the value still works for this visit.
        }
      }
      tell();
    },
    subscribe(f) {
      // Render may be abandoned. Only committed subscribers should keep a store alive.
      if (!listeners.size && key && view) {
        let watch = windows.get(view);
        if (!watch) {
          watch = watchWindow(view);
          windows.set(view, watch);
        }
        stop = watch(key, sync, refresh);
        value = read(value);
      }
      listeners.add(f);
      return () => {
        if (listeners.delete(f) && !listeners.size) {
          stop?.();
          stop = undefined;
        }
      };
    },
  };
}

export function useStore<T extends object>(s: Store<T>): T;
export function useStore<T extends object, U>(s: Store<T>, pick: (v: T) => U): U;
export function useStore<T extends object, U>(s: Store<T>, pick?: (v: T) => U) {
  const get = () => (pick ? pick(s.get()) : s.get());
  return useSyncExternalStore(s.subscribe, get, get);
}
