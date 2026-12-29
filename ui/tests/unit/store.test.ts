import { getEventListeners } from "node:events";
import { afterEach, expect, it, vi } from "vitest";
import { store } from "@/kit/store";

afterEach(() => vi.unstubAllGlobals());

function device() {
  const view = new EventTarget();
  const disk = new Map<string, string>();
  const getItem = vi.fn((key: string) => disk.get(key) ?? null);
  const setItem = vi.fn((key: string, raw: string) => void disk.set(key, raw));
  vi.stubGlobal("window", view);
  vi.stubGlobal("localStorage", { getItem, setItem });
  return {
    view,
    getItem,
    setItem,
    disk,
    change: (key: string | null) => view.dispatchEvent(Object.assign(new Event("storage"), { key })),
    counts: () => ["storage", "focus", "pageshow"].map((event) => getEventListeners(view, event).length),
  };
}

it("shares window listeners only across active stores and routes updates by key", () => {
  const { counts, change, disk, getItem } = device();
  const stores = Array.from({ length: 16 }, (_, i) => store(String(i), {}, { refresh: true }));
  const first = store("0", {});
  const copy = vi.fn();
  const other = vi.fn();
  expect(counts()).toEqual([0, 0, 0]);
  const stops = stores.map((s) => s.subscribe(vi.fn()));
  const stopCopy = first.subscribe(copy);
  const stopOther = first.subscribe(other);
  expect(counts()).toEqual([1, 1, 1]);
  stopCopy();
  getItem.mockClear();
  disk.set("0", '{"n":1}');
  change("0");
  expect(getItem.mock.calls).toEqual([["0"], ["0"]]);
  expect(copy).not.toHaveBeenCalled();
  expect(other).toHaveBeenCalledTimes(1);
  expect(stores[0]!.get()).toEqual({ n: 1 });
  for (const stop of stops) stop();
  expect(counts()).toEqual([1, 0, 0]);
  stopOther();
  expect(counts()).toEqual([0, 0, 0]);
});

it("picks up idle edits on reads, functional writes and between render and subscription", () => {
  const { disk, setItem } = device();
  const s = store("draft", { a: 0, b: 0 });
  const snapshot = s.get();
  expect(s.get()).toBe(snapshot);
  disk.set("draft", '{"a":1}');
  const stop = s.subscribe(vi.fn());
  expect(s.get()).toEqual({ a: 1, b: 0 });
  stop();
  disk.set("draft", '{"a":2}');
  expect(s.get().a).toBe(2);
  disk.set("draft", '{"a":3}');
  s.set((p) => ({ ...p, b: 4 }));
  expect(s.get()).toEqual({ a: 3, b: 4 });
  setItem.mockImplementation(() => {
    throw new Error("No space");
  });
  s.set({ a: 5, b: 6 });
  const again = s.subscribe(vi.fn());
  expect(s.get()).toEqual({ a: 5, b: 6 });
  again();
});

it("merges delayed edits and refreshes once per change on focus, pageshow or storage clear", () => {
  const { disk, view, change } = device();
  const prefs = store("prefs", { scale: 1, dark: false }, { refresh: true });
  const update = vi.fn();
  const stop = prefs.subscribe(update);
  disk.set("prefs", '{"scale":2}');
  prefs.set((p) => ({ ...p, dark: true }));
  expect(prefs.get()).toEqual({ scale: 2, dark: true });
  change("prefs");
  expect(update).toHaveBeenCalledTimes(1);
  disk.set("prefs", '{"scale":3}');
  view.dispatchEvent(new Event("focus"));
  expect(prefs.get().scale).toBe(3);
  disk.set("prefs", '{"scale":4}');
  view.dispatchEvent(new Event("pageshow"));
  expect(prefs.get().scale).toBe(4);
  disk.clear();
  change(null);
  expect(prefs.get()).toEqual({ scale: 1, dark: false });
  expect(update).toHaveBeenCalledTimes(4);
  stop();
});
