import { readFileSync } from "node:fs";
import { afterEach, expect, test, vi } from "vitest";
import { contrast } from "@/kit/palette";

const key = "chausar.prefs";
const settle = () => new Promise<void>((done) => setTimeout(done, 0));

function device(initial: object = {}) {
  const kept = new Map([[key, JSON.stringify(initial)]]);
  const open = async ({
    native = true,
    mac = true,
    supported = true,
    recovery = false,
    legacy = false,
  } = {}) => {
    vi.resetModules();
    const events = new EventTarget();
    const root = { dataset: {} as Record<string, string>, style: { setProperty() {}, removeProperty() {} } };
    const media = new Map<string, EventTarget & { matches: boolean }>();
    const invoke = vi.fn(async (_command: string, { mode }: { mode: string }): Promise<unknown> => mode);
    if (legacy) invoke.mockRejectedValue(new Error("unknown command"));
    const win = Object.assign(events, {
      __CHAUSAR_NATIVE__: native,
      __CHAUSAR_GRAPHICS_RECOVERY__: recovery,
      __TAURI__: { core: { invoke } },
      CSS: { supports: () => supported },
      matchMedia(query: string) {
        const value = Object.assign(new EventTarget(), { matches: false });
        media.set(query, value);
        return value;
      },
    });
    vi.stubGlobal("localStorage", {
      getItem: (name: string) => kept.get(name) ?? null,
      setItem: (name: string, value: string) => kept.set(name, value),
    });
    vi.stubGlobal("navigator", { platform: mac ? "MacIntel" : "Linux" });
    vi.stubGlobal("window", win);
    vi.stubGlobal("document", { documentElement: root });
    const { prefs } = await import("@/kit/prefs");
    const { backdrop, watchBackdrop } = await import("@/kit/backdrop");
    const apply = watchBackdrop(() => prefs.get().backdrop);
    prefs.subscribe(apply);
    apply();
    const change = (name: string, matches: boolean) => {
      const query = media.get(`(${name})`)!;
      query.matches = matches;
      query.dispatchEvent(new Event("change"));
    };
    return {
      invoke,
      emit: (name: string) => events.dispatchEvent(new Event(name)),
      change,
      status: () => backdrop.get().status,
      shown: () => root.dataset.backdrop,
      choose: (backdrop: "translucent" | "blurred" | "solid") => prefs.set((p) => ({ ...p, backdrop })),
    };
  };
  return { open, saved: () => JSON.parse(kept.get(key)!) };
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

test("only a capable installed Mac window can enable a backdrop", async () => {
  for (const options of [{ native: false }, { mac: false }, { supported: false }]) {
    const unsupported = await device({ backdrop: "blurred" }).open(options);
    await settle();
    expect(unsupported.invoke).not.toHaveBeenCalled();
    expect(unsupported.status()).toBe("unsupported");
    expect(unsupported.shown()).toBeUndefined();
  }
  const older = await device().open({ legacy: true });
  await settle();
  expect(older.status()).toBe("unsupported");
  expect(older.shown()).toBeUndefined();
});

test("default and invalid values stay solid, opt-in applies on reload and on focus in other windows", async () => {
  for (const backdrop of [undefined, true, "other"]) {
    const view = await device({ backdrop }).open();
    await settle();
    expect(view.invoke.mock.calls).toEqual([["window_backdrop", { mode: "solid" }]]);
    expect(view.shown()).toBeUndefined();
  }
  const desk = device({ theme: "dark", palette: { id: "Rose", name: "Rose", accent: "#ce7580" } });
  const first = await desk.open();
  await settle();
  first.choose("translucent");
  expect(first.shown()).toBeUndefined();
  await settle();
  expect(first.shown()).toBe("translucent");
  const agent = await desk.open();
  await settle();
  expect(agent.shown()).toBe("translucent");
  first.choose("blurred");
  agent.emit("focus");
  await settle();
  expect(agent.shown()).toBe("blurred");
  expect(agent.invoke).toHaveBeenLastCalledWith("window_backdrop", { mode: "blurred" });
  agent.choose("solid");
  expect(agent.shown()).toBeUndefined();
  await settle();
  expect(desk.saved()).toMatchObject({ backdrop: "solid", theme: "dark", palette: { id: "Rose" } });
});

test("native and web accessibility settings suspend effects without clearing the opt-in", async () => {
  const desk = device({ backdrop: "blurred" });
  const view = await desk.open();
  await settle();
  for (const query of [
    "prefers-reduced-transparency: reduce",
    "prefers-contrast: more",
    "forced-colors: active",
  ]) {
    view.change(query, true);
    expect(view.shown()).toBeUndefined();
    await settle();
    expect(view.status()).toBe("accessibility");
    expect(view.invoke).toHaveBeenLastCalledWith("window_backdrop", { mode: "solid" });
    view.change(query, false);
    await settle();
    expect(view.shown()).toBe("blurred");
  }
  view.invoke.mockResolvedValueOnce("accessibility");
  view.emit("chausar-display-options");
  await settle();
  expect(view.shown()).toBeUndefined();
  expect(view.status()).toBe("accessibility");
  view.emit("chausar-display-options");
  await settle();
  expect(view.shown()).toBe("blurred");
  const safe = await desk.open({ recovery: true });
  await settle();
  expect(safe.shown()).toBeUndefined();
  expect(desk.saved().backdrop).toBe("blurred");
});

test("a late acknowledgement, refused write or mismatched mode cannot expose the page", async () => {
  const view = await device().open();
  await settle();
  const slow = Promise.withResolvers<string>();
  view.invoke.mockReturnValueOnce(slow.promise);
  view.choose("blurred");
  await settle();
  view.choose("solid");
  slow.resolve("blurred");
  await settle();
  expect(view.shown()).toBeUndefined();
  expect(view.invoke).toHaveBeenLastCalledWith("window_backdrop", { mode: "solid" });
  view.invoke.mockRejectedValueOnce(new Error("unavailable"));
  view.choose("blurred");
  await settle();
  expect(view.status()).toBe("failed");
  expect(view.shown()).toBeUndefined();
  view.invoke.mockResolvedValueOnce("translucent");
  view.emit("focus");
  await settle();
  expect(view.shown()).toBeUndefined();
  view.emit("focus");
  await settle();
  expect(view.shown()).toBe("blurred");
});

test("window chrome text clears 4.5:1 over the worst desktop in each theme", () => {
  const css = readFileSync(new URL("../../src/styles/base.css", import.meta.url), "utf8");
  const rules = [...css.matchAll(/:root\[data-backdrop\]([^ ]*) \[data-window-chrome\] \{([^}]+)\}/g)];
  expect(rules).toHaveLength(2);
  for (const [, theme, rule] of rules) {
    const opacity = Number(rule!.match(/\/ (\d+)%\)/)?.[1]) / 100;
    const worst = theme ? Math.ceil(255 * (1 - opacity)) : Math.floor(255 * opacity);
    const bg = "#" + worst.toString(16).padStart(2, "0").repeat(3);
    const colors = rule!.match(/#[\da-f]{6}/gi)!;
    expect(colors).toHaveLength(5);
    for (const color of colors) expect(contrast(color, bg)).toBeGreaterThanOrEqual(4.5);
  }
});

test("a selected theme follows edits, removal and folder recovery without a focus change", async () => {
  vi.useFakeTimers();
  try {
    const palette = { id: "Lake", name: "Lake", accent: "#338855" };
    const invoke = vi.fn().mockResolvedValue({ palettes: [palette], skipped: 0, limited: false });
    const doc = Object.assign(new EventTarget(), { visibilityState: "visible" });
    vi.stubGlobal("document", doc);
    vi.stubGlobal(
      "window",
      Object.assign(new EventTarget(), { __TAURI__: { core: { invoke } }, setInterval }),
    );
    const { paletteFiles, watchPalettes } = await import("@/kit/palette-files");
    const updates: (string | undefined)[] = [];
    watchPalettes(
      () => true,
      () => updates.push(paletteFiles.get().palettes[0]?.accent),
    );
    await vi.advanceTimersByTimeAsync(0);
    expect(invoke).toHaveBeenCalledWith("device_palettes");
    invoke.mockResolvedValueOnce({
      palettes: [{ ...palette, accent: "#dea854" }],
      skipped: 0,
      limited: false,
    });
    invoke.mockResolvedValueOnce({ palettes: [], skipped: 0, limited: false });
    invoke.mockRejectedValueOnce(new Error("folder missing"));
    await vi.advanceTimersByTimeAsync(20000);
    expect(updates).toEqual(["#338855", "#dea854", undefined, undefined, "#338855"]);
    doc.visibilityState = "hidden";
    await vi.advanceTimersByTimeAsync(5000);
    expect(invoke).toHaveBeenCalledTimes(5);
  } finally {
    vi.useRealTimers();
  }
});
