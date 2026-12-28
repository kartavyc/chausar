import { afterEach, expect, test, vi } from "vitest";

const key = "chausar.prefs";

/** One browser's storage, opened afresh each time the app is loaded again. */
function device(saved?: object) {
  const kept = new Map<string, string>(saved ? [[key, JSON.stringify(saved)]] : []);
  return async () => {
    vi.resetModules();
    const root = { dataset: {} as Record<string, string>, style: { setProperty() {}, removeProperty() {} } };
    vi.stubGlobal("localStorage", {
      getItem: (name: string) => kept.get(name) ?? null,
      setItem: (name: string, value: string) => void kept.set(name, value),
    });
    vi.stubGlobal("document", { documentElement: root });
    vi.stubGlobal("window", { addEventListener() {}, matchMedia: () => ({ matches: false }) });
    const { prefs, applyPrefs } = await import("@/kit/prefs");
    prefs.subscribe(applyPrefs);
    applyPrefs();
    return { prefs, shown: root.dataset };
  };
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

test("settings saved before these choices keep the shipped font and movement", async () => {
  const load = device({ theme: "dark", textScale: 1.12 });
  const { prefs, shown } = await load();
  expect(prefs.get()).toMatchObject({ font: "chausar", reduceMotion: false, textScale: 1.12 });
  expect(shown).toEqual({ theme: "dark" });
});

test("a font and reduced motion apply at once, survive a reload and can be undone", async () => {
  const load = device();
  const first = await load();
  first.prefs.set((p) => ({ ...p, font: "system", reduceMotion: true }));
  expect(first.shown).toEqual({ theme: "light", font: "system", motion: "reduced" });

  const again = await load();
  expect(again.shown).toEqual(first.shown);
  again.prefs.set((p) => ({ ...p, font: "chausar", reduceMotion: false }));
  expect(again.shown).toEqual({ theme: "light" });
  expect((await load()).shown).toEqual({ theme: "light" });
});

test("stored values that are not choices change nothing", async () => {
  const { shown } = await device({ font: "Comic Sans MS", reduceMotion: "false" })();
  expect(shown).toEqual({ theme: "light" });
});
