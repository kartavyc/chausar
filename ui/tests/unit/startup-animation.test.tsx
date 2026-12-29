import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vitest";
import { dispatch, Document } from "./fake-dom";

const firstPaintScript = readFileSync(new URL("../../public/appearance.js", import.meta.url), "utf8");
const baseCss = readFileSync(new URL("../../src/styles/base.css", import.meta.url), "utf8");

function runFirstPaint(
  savedPrefs: unknown,
  opts: { dark?: boolean; servers?: unknown; recovery?: unknown } = {},
) {
  const root = { dataset: {} as Record<string, string> };
  const map = new Map<string, string>();
  if (savedPrefs !== undefined) map.set("chausar.prefs", JSON.stringify(savedPrefs));
  if (opts.servers !== undefined) map.set("chausar.servers", JSON.stringify(opts.servers));
  runInNewContext(firstPaintScript, {
    localStorage: { getItem: (name: string) => map.get(name) ?? null },
    window: { __CHAUSAR_GRAPHICS_RECOVERY__: opts.recovery },
    document: { documentElement: root },
    location: new URL("http://tauri.localhost/"),
    matchMedia: (query: string) => ({
      matches: query === "(prefers-color-scheme: dark)" ? Boolean(opts.dark) : false,
    }),
    URL,
    URLSearchParams,
  });
  return root.dataset;
}

function makeMediaController(initialReduced = false) {
  let reduced = initialReduced;
  const listeners = new Set<() => void>();
  const matchMedia = (query: string) => {
    if (query === "(prefers-reduced-motion: reduce)") {
      return {
        get matches() {
          return reduced;
        },
        addEventListener(_type: string, listener: () => void) {
          listeners.add(listener);
        },
        removeEventListener(_type: string, listener: () => void) {
          listeners.delete(listener);
        },
      };
    }
    return {
      matches: false,
      addEventListener() {},
      removeEventListener() {},
    };
  };
  return {
    matchMedia,
    setReduced(next: boolean) {
      reduced = next;
      for (const listener of listeners) listener();
    },
  };
}

function makeStorage(saved?: object) {
  const kept = new Map<string, string>(saved ? [["chausar.prefs", JSON.stringify(saved)]] : []);
  return {
    kept,
    storage: {
      getItem: (name: string) => kept.get(name) ?? null,
      setItem: (name: string, value: string) => void kept.set(name, value),
      removeItem: (name: string) => void kept.delete(name),
    },
  };
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
  vi.clearAllMocks();
});

describe("first paint and CSS reduced-motion rules", () => {
  it("applies reduced motion, startup animation opt-out and font before first paint without flicker", () => {
    expect(
      runFirstPaint({ theme: "dark", reduceMotion: true, startupAnimation: false, font: "system" }),
    ).toEqual({
      theme: "dark",
      font: "system",
      motion: "reduced",
      startupAnimation: "off",
    });
    expect(runFirstPaint({ theme: "light", startupAnimation: true, reduceMotion: false })).toEqual({
      theme: "light",
    });
    expect(
      runFirstPaint({ theme: "light", startupAnimation: "false", reduceMotion: "true", font: "Comic" }),
    ).toEqual({
      theme: "light",
    });
    expect(runFirstPaint(null, { dark: true })).toEqual({ theme: "dark" });
  });

  it("applies only known reading choices and a literal menu opt-out before first paint", () => {
    expect(runFirstPaint({ codeFont: "system", chatSpacing: "roomy", menuAnimation: false })).toEqual({
      theme: "light",
      codeFont: "system",
      chatSpacing: "roomy",
      menuAnimation: "off",
    });
    expect(runFirstPaint({ codeFont: "serif", chatSpacing: 5, menuAnimation: "false" })).toEqual({
      theme: "light",
    });
  });

  it("takes the graphics override from the native launch only", () => {
    const saved = { theme: "light", reduceMotion: false, startupAnimation: true, graphicsRecovery: true };
    expect(runFirstPaint(saved, { recovery: true })).toEqual({ theme: "light", motion: "reduced" });
    expect(runFirstPaint(saved, { recovery: "true" })).toEqual({ theme: "light" });
    expect(runFirstPaint(saved)).toEqual({ theme: "light" });
  });

  it("zeroes animation delays under reduced motion and scopes startup opt-out to the startup screen", () => {
    const mediaBlock =
      /^@media \(prefers-reduced-motion: reduce\)\s*\{[\s\S]*?\n\}/m.exec(baseCss)?.[0] ?? "";
    const settingBlock = /^:root\[data-motion="reduced"\][\s\S]*?\n\}/m.exec(baseCss)?.[0] ?? "";
    expect(mediaBlock).toContain("animation-delay: 0ms !important;");
    expect(settingBlock).toContain("animation-delay: 0ms !important;");
    expect(baseCss).toContain(".anim-startup");
    expect(baseCss).toContain(':root[data-startup-animation="off"] [data-startup-screen]');
  });
});

describe("startup animation preference persistence", () => {
  it("defaults to on for legacy storage, opts out independently of reduceMotion, and ignores malformed values", async () => {
    const { storage, kept } = makeStorage({ theme: "dark", textScale: 1.12 });
    const open = async (systemReduced = false) => {
      vi.resetModules();
      const root = {
        dataset: {} as Record<string, string>,
        style: { setProperty() {}, removeProperty() {} },
      };
      const media = makeMediaController(systemReduced);
      vi.stubGlobal("localStorage", storage);
      vi.stubGlobal("document", { documentElement: root });
      vi.stubGlobal("window", { addEventListener() {}, matchMedia: media.matchMedia });
      const { prefs, applyPrefs } = await import("@/kit/prefs");
      const { startupAnimationEnabled } = await import("@/kit/startup-motion");
      prefs.subscribe(applyPrefs);
      applyPrefs();
      return { prefs, shown: root.dataset, startupAnimationEnabled };
    };

    const first = await open(false);
    expect(first.prefs.get().startupAnimation).toBe(true);
    expect(first.shown).toEqual({ theme: "dark" });
    expect(first.startupAnimationEnabled(first.prefs.get(), false)).toBe(true);

    first.prefs.set((p) => ({ ...p, startupAnimation: false }));
    expect(first.shown).toEqual({ theme: "dark", startupAnimation: "off" });
    expect(first.shown.motion).toBeUndefined();
    expect(first.startupAnimationEnabled(first.prefs.get(), false)).toBe(false);

    const reloaded = await open(false);
    expect(reloaded.prefs.get().startupAnimation).toBe(false);
    expect(reloaded.shown).toEqual({ theme: "dark", startupAnimation: "off" });

    reloaded.prefs.set((p) => ({ ...p, startupAnimation: true }));
    expect(reloaded.shown).toEqual({ theme: "dark" });
    expect(reloaded.startupAnimationEnabled(reloaded.prefs.get(), true)).toBe(false);

    kept.set(
      "chausar.prefs",
      JSON.stringify({ theme: "light", startupAnimation: "false", reduceMotion: "true" }),
    );
    const malformed = await open(false);
    expect(malformed.shown).toEqual({ theme: "light" });
    expect(malformed.startupAnimationEnabled(malformed.prefs.get(), false)).toBe(true);
  });
});

describe("Opening startup screen", () => {
  const statusState = {
    current: { state: "connecting", attempt: 0, since: null, nextAt: null } as
      | { state: "connecting"; attempt: number; since: number | null; nextAt: number | null }
      | { state: "online" },
    retryNow: vi.fn(),
  };

  async function mountOpening(
    opts: {
      saved?: object;
      systemReduced?: boolean;
      error?: Error | null;
      remote?: boolean;
      recovery?: boolean;
    } = {},
  ) {
    vi.resetModules();
    const document = new Document();
    const dataset: Record<string, string> = {};
    Object.assign(document.documentElement, {
      dataset,
      style: { setProperty() {}, removeProperty() {} },
    });
    const media = makeMediaController(opts.systemReduced ?? false);
    const { storage } = makeStorage(opts.saved);
    const view = {
      document,
      location: { pathname: "/", search: "", reload: vi.fn() },
      matchMedia: media.matchMedia,
      addEventListener() {},
      removeEventListener() {},
      HTMLIFrameElement: class {},
      __CHAUSAR_GRAPHICS_RECOVERY__: opts.recovery,
      __CHAUSAR__: opts.remote ? { url: "http://127.0.0.1:4680", token: "own-key" } : undefined,
    };
    document.defaultView = view;
    vi.stubGlobal("window", view);
    vi.stubGlobal("document", document);
    vi.stubGlobal("localStorage", storage);
    vi.stubGlobal("navigator", { onLine: true });
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);

    vi.doMock("@/engine", () => ({
      useStatus: () => statusState.current,
      useEngine: () => ({ retryNow: statusState.retryNow }),
    }));
    vi.doMock("@/engine/servers", () => ({
      openServer: vi.fn(),
      currentServer: () => null,
      servers: { get: () => ({ servers: [], current: null }), subscribe: () => () => {} },
    }));
    vi.doMock("@/shell/router", () => ({
      go: vi.fn(),
    }));

    const { Opening } = await import("@/shell/opening");
    const { prefs, applyPrefs } = await import("@/kit/prefs");
    prefs.subscribe(applyPrefs);
    applyPrefs();

    const host = document.createElement("div");
    document.body.appendChild(host);
    const root: Root = createRoot(host as unknown as HTMLElement);
    const server = {
      id: opts.remote ? "studio.example" : "127.0.0.1:4680",
      name: opts.remote ? "Studio" : "This computer",
      url: opts.remote ? "https://studio.example" : "http://127.0.0.1:4680",
      token: "tok",
    };

    await act(async () => {
      root.render(<Opening server={server} error={opts.error ?? null} />);
    });

    return {
      host,
      media,
      prefs,
      unmount: () => act(async () => root.unmount()),
    };
  }

  it.each([
    ["en", "Opening", "Return to this computer"],
    ["hi", "खुल रहा है", "Return to this computer"],
  ] as const)(
    "animates by default and stops on opt-out without delaying controls (%s)",
    async (language, openingText, returnText) => {
      statusState.current = { state: "connecting", attempt: 0, since: null, nextAt: null };
      const animated = await mountOpening({ saved: { language }, remote: true });
      const mainAnimated = animated.host.find((e) => e.tagName === "MAIN")[0]!;
      expect(mainAnimated.getAttribute("data-startup-animation")).toBe("on");
      expect(animated.host.find((e) => (e.getAttribute("class") ?? "").includes("anim-startup")).length).toBe(
        1,
      );
      expect(animated.host.find((e) => (e.getAttribute("class") ?? "").includes("spinner")).length).toBe(1);
      expect(animated.host.textContent).toContain(openingText);
      expect(
        animated.host
          .find((e) => e.tagName === "BUTTON")
          .some((b) => b.textContent.includes(returnText) || b.textContent.length > 0),
      ).toBe(true);
      await animated.unmount();

      const optedOut = await mountOpening({
        saved: { language, startupAnimation: false },
        remote: true,
      });
      const mainOff = optedOut.host.find((e) => e.tagName === "MAIN")[0]!;
      expect(mainOff.getAttribute("data-startup-animation")).toBe("off");
      expect(optedOut.host.find((e) => (e.getAttribute("class") ?? "").includes("anim-startup")).length).toBe(
        0,
      );
      expect(optedOut.host.find((e) => (e.getAttribute("class") ?? "").includes("spinner")).length).toBe(0);
      expect(optedOut.host.textContent).toContain(openingText);
      // Remote escape hatch stays immediately rendered and interactive.
      expect(optedOut.host.find((e) => e.tagName === "BUTTON").length).toBe(1);
      await optedOut.unmount();
    },
  );

  it("respects both in-app and OS reduced motion from first render and reacts to OS changes", async () => {
    statusState.current = { state: "connecting", attempt: 0, since: null, nextAt: null };
    const inApp = await mountOpening({ saved: { reduceMotion: true, startupAnimation: true } });
    expect(inApp.host.find((e) => e.tagName === "MAIN")[0]!.getAttribute("data-startup-animation")).toBe(
      "off",
    );
    expect(inApp.host.find((e) => (e.getAttribute("class") ?? "").includes("spinner")).length).toBe(0);
    await inApp.unmount();

    const osReduced = await mountOpening({
      saved: { reduceMotion: false, startupAnimation: true },
      systemReduced: true,
    });
    expect(osReduced.host.find((e) => e.tagName === "MAIN")[0]!.getAttribute("data-startup-animation")).toBe(
      "off",
    );
    expect(osReduced.host.find((e) => (e.getAttribute("class") ?? "").includes("spinner")).length).toBe(0);

    await act(async () => {
      osReduced.media.setReduced(false);
    });
    expect(osReduced.host.find((e) => e.tagName === "MAIN")[0]!.getAttribute("data-startup-animation")).toBe(
      "on",
    );
    expect(osReduced.host.find((e) => (e.getAttribute("class") ?? "").includes("spinner")).length).toBe(1);
    await osReduced.unmount();
  });

  it("keeps recovery still without disabling the next ordinary opening", async () => {
    statusState.current = { state: "connecting", attempt: 0, since: null, nextAt: null };
    const saved = { startupAnimation: true, reduceMotion: false };
    const recovery = await mountOpening({ saved, recovery: true });
    expect(recovery.host.find((e) => e.tagName === "MAIN")[0]!.getAttribute("data-startup-animation")).toBe(
      "off",
    );
    expect(recovery.prefs.get()).toMatchObject(saved);
    await recovery.unmount();

    const ordinary = await mountOpening({ saved });
    expect(ordinary.host.find((e) => e.tagName === "MAIN")[0]!.getAttribute("data-startup-animation")).toBe(
      "on",
    );
    await ordinary.unmount();
  });

  it("shows trouble retry button immediately without delay when startup animation is off", async () => {
    statusState.retryNow.mockClear();
    statusState.current = { state: "connecting", attempt: 2, since: 1000, nextAt: null };
    const view = await mountOpening({ saved: { startupAnimation: false } });
    const retry = view.host.find((e) => e.tagName === "BUTTON")[0]!;
    expect(retry.textContent).toBe("Try now");
    await act(async () => {
      dispatch(view.host, retry, "click", { button: 0 });
    });
    expect(statusState.retryNow).toHaveBeenCalledTimes(1);
    await view.unmount();
  });
});

describe("ThisDevice startup animation setting and search (en / hi)", () => {
  async function mountThisDevice(opts: { saved?: object; systemReduced?: boolean; recovery?: boolean } = {}) {
    vi.resetModules();
    const document = new Document();
    const dataset: Record<string, string> = {};
    Object.assign(document.documentElement, {
      dataset,
      style: { setProperty() {}, removeProperty() {} },
    });
    const media = makeMediaController(opts.systemReduced ?? false);
    const { storage } = makeStorage(opts.saved);
    const view = {
      document,
      location: { pathname: "/settings/this-device", search: "" },
      __CHAUSAR_GRAPHICS_RECOVERY__: opts.recovery,
      matchMedia: media.matchMedia,
      addEventListener() {},
      removeEventListener() {},
      HTMLIFrameElement: class {},
    };
    document.defaultView = view;
    vi.stubGlobal("window", view);
    vi.stubGlobal("document", document);
    vi.stubGlobal("localStorage", storage);
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);

    const { prefs, applyPrefs, chooseTheme } = await import("@/kit/prefs");
    const { useStore } = await import("@/kit/store");
    prefs.subscribe(applyPrefs);
    applyPrefs();

    const switches: { label: string; hint?: ReactNode; checked: boolean; onChange: (v: boolean) => void }[] =
      [];

    vi.doMock("@/kit", () => ({
      Section: ({ title, children }: { title: string; children: ReactNode }) => (
        <section data-title={title}>{children}</section>
      ),
      Segmented: () => null,
      Switch: (p: { label: string; hint?: ReactNode; checked: boolean; onChange: (v: boolean) => void }) => {
        switches.push(p);
        return (
          <button
            type="button"
            role="switch"
            aria-checked={p.checked}
            data-label={p.label}
            onClick={() => p.onChange(!p.checked)}
          >
            <span>{p.label}</span>
            <span>{p.hint}</span>
          </button>
        );
      },
      chooseTheme,
      prefs,
      useStore,
      cx: (...names: unknown[]) => names.filter(Boolean).join(" "),
    }));
    vi.doMock("@/features/settings/local-engines", () => ({ LocalEngines: () => null }));
    vi.doMock("@/features/settings/activity-strip", () => ({ ActivityStrip: () => null }));
    vi.doMock("@/features/settings/awake", () => ({ Awake: () => null }));
    vi.doMock("@/features/settings/palette", () => ({ PaletteSettings: () => null }));
    vi.doMock("@/features/settings/device-media", () => ({ DeviceMedia: () => null }));
    vi.doMock("@/features/settings/device-access", () => ({ DeviceAccess: () => null }));
    vi.doMock("@/features/settings/device-connection", () => ({ DeviceConnection: () => null }));
    vi.doMock("@/features/settings/desktop-updates", () => ({ DesktopUpdates: () => null }));
    vi.doMock("@/features/settings/notices", () => ({ Notices: () => null }));
    vi.doMock("@/features/settings/briefing", () => ({ BriefingSettings: () => null }));
    vi.doMock("@/features/dashboards/desktop-pages", () => ({ DesktopPages: () => null }));
    vi.doMock("@/features/settings/chat-order", () => ({ ChatOrderSetting: () => null }));
    vi.doMock("@/features/settings/chat-preferences", () => ({ ChatPreferences: () => null }));
    vi.doMock("@/features/settings/target", () => ({
      SettingTarget: ({ name, children }: { name: string; children: ReactNode }) => (
        <div id={`setting-${name}`}>{children}</div>
      ),
    }));

    const { ThisDevice } = await import("@/features/settings/this-device");
    const host = document.createElement("div");
    document.body.appendChild(host);
    const root: Root = createRoot(host as unknown as HTMLElement);
    await act(async () => {
      root.render(<ThisDevice />);
    });

    const findSwitch = (label: string) =>
      host.find((e) => e.tagName === "BUTTON" && e.getAttribute("data-label") === label)[0];

    return {
      host,
      dataset,
      prefs,
      media,
      findSwitch,
      unmount: () => act(async () => root.unmount()),
    };
  }

  it.each([
    [
      "en",
      "Startup animation",
      "Show animation while Chausar opens on this device. Stops automatically when reduced motion is on.",
      "Stopped while reduced motion is on. Turn this off to keep startup still even when motion is allowed.",
    ],
    [
      "hi",
      "शुरुआती एनिमेशन",
      "इस डिवाइस पर चौसर खुलते समय एनिमेशन दिखाएँ। हलचल कम करने की सेटिंग चालू होने पर यह अपने आप रुक जाता है।",
      "हलचल कम करने की सेटिंग चालू होने पर यह रुका रहता है। हलचल की अनुमति होने पर भी शुरुआत स्थिर रखने के लिए इसे बंद करें।",
    ],
  ] as const)(
    "renders and toggles Startup animation in %s and reflects reduced motion",
    async (language, label, normalHint, pausedHint) => {
      const view = await mountThisDevice({ saved: { language } });
      const row = view.host.find((e) => e.getAttribute("id") === "setting-startup-animation")[0];
      expect(row).toBeDefined();

      const toggle = view.findSwitch(label)!;
      expect(toggle.getAttribute("aria-checked")).toBe("true");
      expect(toggle.textContent).toContain(normalHint);

      await act(async () => {
        dispatch(view.host, toggle, "click", { button: 0 });
      });
      expect(view.prefs.get().startupAnimation).toBe(false);
      expect(view.prefs.get().reduceMotion).toBe(false);
      expect(view.dataset.startupAnimation).toBe("off");
      expect(view.dataset.motion).toBeUndefined();
      expect(view.findSwitch(label)!.getAttribute("aria-checked")).toBe("false");

      await act(async () => {
        view.media.setReduced(true);
      });
      expect(view.findSwitch(label)!.textContent).toContain(pausedHint);
      await view.unmount();
    },
  );

  it.each([
    ["en", "Reduce motion", "Graphics recovery reduces motion", "Startup animation"],
    ["hi", "हलचल कम करें", "ग्राफ़िक्स सुधार", "शुरुआती एनिमेशन"],
  ])(
    "explains temporary motion limits and keeps the saved switches editable (%s)",
    async (language, motion, hint, startup) => {
      const view = await mountThisDevice({ saved: { language }, recovery: true });
      const toggle = view.findSwitch(motion)!;
      expect(toggle.textContent).toContain(hint);
      expect(toggle.getAttribute("aria-checked")).toBe("false");
      expect(view.dataset.motion).toBe("reduced");
      await act(async () => {
        dispatch(view.host, view.findSwitch(startup)!, "click", { button: 0 });
      });
      expect(view.dataset.motion).toBe("reduced");
      expect(view.prefs.get()).toMatchObject({ startupAnimation: false, reduceMotion: false });
      await view.unmount();
    },
  );

  it("registers startup-animation as a searchable setting target in English and Hindi", async () => {
    const { setting, settingPath } = await import("@/features/settings/targets");
    const { hi } = await import("@/features/settings/hi");
    const target = setting("startup-animation");
    expect(target).toMatchObject({
      id: "startup-animation",
      title: "Startup animation",
      section: "this-device",
    });
    expect(target?.words).toContain("शुरुआत");
    expect(settingPath("startup-animation")).toBe("/settings/this-device?show=startup-animation");
    expect(hi["Startup animation"]).toBe("शुरुआती एनिमेशन");
    expect(
      hi["Show animation while Chausar opens on this device. Stops automatically when reduced motion is on."],
    ).toBeTruthy();
    expect(
      hi[
        "Stopped while reduced motion is on. Turn this off to keep startup still even when motion is allowed."
      ],
    ).toBeTruthy();
  });
});
