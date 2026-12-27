import { useSyncExternalStore } from "react";

/** A small value shared by the whole app and, if it has a key, remembered on this device. */
export type Store<T> = {
  get(): T;
  set(next: T | ((v: T) => T)): void;
  subscribe(f: () => void): () => void;
};

export function store<T extends object>(key: string | null, initial: T): Store<T> {
  const read = (): T => {
    if (!key || typeof localStorage === "undefined") return initial;
    try {
      return { ...initial, ...(JSON.parse(localStorage.getItem(key) ?? "{}") as Partial<T>) };
    } catch {
      return initial;
    }
  };
  let value = read();
  const listeners = new Set<() => void>();
  const tell = () => listeners.forEach((l) => l());
  if (key && typeof window !== "undefined") {
    // Another window changed it.
    window.addEventListener("storage", (e) => {
      if (e.key === key) {
        value = read();
        tell();
      }
    });
  }
  return {
    get: () => value,
    set(next) {
      value = typeof next === "function" ? next(value) : next;
      if (key) {
        try {
          localStorage.setItem(key, JSON.stringify(value));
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
