import { useSyncExternalStore } from "react";

/** A small value shared by the whole app and, if it has a key, remembered on this device. */
export type Store<T> = {
  get(): T;
  set(next: T | ((v: T) => T)): void;
  subscribe(f: () => void): () => void;
};

export function store<T extends object>(key: string | null, initial: T, { refresh = false } = {}): Store<T> {
  let last: string | null | undefined;
  const read = (fallback = initial): T => {
    if (!key) return fallback;
    try {
      const raw = localStorage.getItem(key);
      if (refresh && raw === last) return fallback;
      if (refresh) last = raw;
      return { ...initial, ...(JSON.parse(raw ?? "{}") as Partial<T>) };
    } catch {
      return fallback;
    }
  };
  let value = read();
  const listeners = new Set<() => void>();
  const tell = () => listeners.forEach((l) => l());
  if (key && typeof window !== "undefined") {
    // Another window changed it.
    const sync = () => {
      const updated = read(refresh ? value : initial);
      if (refresh && updated === value) return;
      value = updated;
      tell();
    };
    window.addEventListener("storage", (e) => {
      if (e.key === key || (refresh && e.key === null)) sync();
    });
    if (refresh) {
      window.addEventListener("pageshow", sync);
      window.addEventListener("focus", sync);
    }
  }
  return {
    get: () => value,
    set(next) {
      // A window can edit its own preferences before another window's storage event arrives.
      if (refresh) value = read(value);
      value = typeof next === "function" ? next(value) : next;
      if (key) {
        try {
          const raw = JSON.stringify(value);
          localStorage.setItem(key, raw);
          if (refresh) last = raw;
        } catch {
          // Private windows may refuse storage; the value still works for this visit.
        }
      }
      tell();
    },
    subscribe(f) {
      listeners.add(f);
      return () => void listeners.delete(f);
    },
  };
}

export function useStore<T extends object>(s: Store<T>): T;
export function useStore<T extends object, U>(s: Store<T>, pick: (v: T) => U): U;
export function useStore<T extends object, U>(s: Store<T>, pick?: (v: T) => U) {
  const get = () => (pick ? pick(s.get()) : s.get());
  return useSyncExternalStore(s.subscribe, get, get);
}
