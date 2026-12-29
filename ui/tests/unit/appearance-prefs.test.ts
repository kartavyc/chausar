import { afterEach, expect, test, vi } from "vitest";

const key = "chausar.prefs";

/** One browser's storage, opened afresh each time the app is loaded again. */
function device(saved?: object) {
  const kept = new Map<string, string>(saved ? [[key, JSON.stringify(saved)]] : []);
  return async () => {
    vi.resetModules();
    const styles: Record<string, string> = {};
    const root = {
      dataset: {} as Record<string, string>,
      style: {
        setProperty: (key: string, value: string) => {
          styles[key] = value;
        },
        removeProperty: (key: string) => {
          delete styles[key];
        },
      },
    };
    vi.stubGlobal("localStorage", {
      getItem: (name: string) => kept.get(name) ?? null,
      setItem: (name: string, value: string) => void kept.set(name, value),
    });
    vi.stubGlobal("document", { documentElement: root });
    vi.stubGlobal("window", { addEventListener() {}, matchMedia: () => ({ matches: false }) });
    const { prefs, applyPrefs } = await import("@/kit/prefs");
    prefs.subscribe(applyPrefs);
    applyPrefs();
    return { prefs, shown: root.dataset, styles };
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

test("logo colour is validated, readable in both themes, persisted and reset", async () => {
  const { contrast } = await import("@/kit/palette");
  const load = device();
  const first = await load();
  expect(first.styles["--logo-color"]).toBeUndefined();
  first.prefs.set((p) => ({ ...p, logoColor: "#ffffff" }));
  expect(contrast(first.styles["--logo-color"]!, "#ffffff")).toBeGreaterThanOrEqual(4.5);
  const again = await load();
  expect(again.styles["--logo-color"]).toBe(first.styles["--logo-color"]);
  again.prefs.set((p) => ({ ...p, theme: "dark", logoColor: "#000000" }));
  expect(contrast(again.styles["--logo-color"]!, "#17181a")).toBeGreaterThanOrEqual(4.5);
  again.prefs.set((p) => ({ ...p, logoColor: "url(evil)" }));
  expect(again.styles["--logo-color"]).toBeUndefined();
  again.prefs.set((p) => ({ ...p, logoColor: null }));
  expect((await load()).styles["--logo-color"]).toBeUndefined();
});

test("reading choices apply live and reset together without changing other device preferences", async () => {
  const load = device({
    theme: "dark",
    font: "system",
    textScale: 1.25,
    startupAnimation: false,
    reduceMotion: true,
  });
  const { prefs, shown } = await load();
  const before = { ...shown };
  expect(before).toEqual({ theme: "dark", font: "system", startupAnimation: "off", motion: "reduced" });
  prefs.set((p) => ({ ...p, codeFont: "chausar", chatSpacing: "compact", menuAnimation: false }));
  expect(shown).toEqual({ ...before, codeFont: "chausar", chatSpacing: "compact", menuAnimation: "off" });
  const next = await load();
  expect(next.shown).toEqual(shown);
  const { readingDefaults } = await import("@/kit/appearance");
  next.prefs.set((p) => ({ ...p, ...readingDefaults }));
  expect(next.shown).toEqual(before);
  const reset = await load();
  expect(reset.shown).toEqual(before);
  expect(reset.styles["--text-scale"]).toBe("1.25");
});

test("malformed choices cannot inject styles or shrink the app out of reach", async () => {
  for (const textScale of [0, -1, 100, "1.25", null, {}, "var(--bad)"]) {
    const { shown, styles, prefs } = await device({
      codeFont: "serif",
      chatSpacing: ["roomy"],
      menuAnimation: "false",
      textScale,
      theme: "light",
      font: "system",
    })();
    expect(styles["--text-scale"]).toBe("1");
    expect(shown).toEqual({ theme: "light", font: "system" });
    const { readingDefaults, readingFor } = await import("@/kit/appearance");
    expect(readingFor(prefs.get())).toEqual(readingDefaults);
  }
});
