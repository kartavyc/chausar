import { afterEach, expect, test, vi } from "vitest";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

async function open(desktop = true) {
  const base = "https://tauri.localhost";
  const entries = [
    { url: new URL("https://elsewhere.invalid/before"), state: null as { i?: number } | null },
    { url: new URL("/agents", base), state: null },
    { url: new URL("https://elsewhere.invalid/after"), state: null },
  ];
  let current = 1;
  const moves: number[] = [];
  const storage = new Map<string, string>();
  const view = Object.assign(new EventTarget(), {
    __TAURI__: desktop ? {} : undefined,
    sessionStorage: {
      getItem: (key: string) => storage.get(key),
      setItem: (key: string, value: string) => storage.set(key, value),
    },
    performance: { getEntriesByType: () => [{ type: "reload" }] },
    history: {
      get length() {
        return entries.length;
      },
      get state() {
        return entries[current]!.state;
      },
      pushState(state: { i: number }, _: string, to: string) {
        entries.splice(++current, Infinity, { state, url: new URL(to, base) });
      },
      replaceState(state: { i: number }, _: string, to: string) {
        entries[current] = { state, url: new URL(to, base) };
      },
      back: () => moves.push(-1),
      forward: () => moves.push(1),
    },
  });
  Object.defineProperty(view, "location", { get: () => entries[current]!.url });
  const doc = { activeElement: null as object | null, querySelector: vi.fn<() => object | null>(() => null) };
  vi.stubGlobal("window", view);
  vi.stubGlobal("document", doc);
  const router = await import("@/shell/router");
  const { listenToDesktopHistory } = await import("@/shell/desktop-history");
  const stop = listenToDesktopHistory();
  return {
    ...router,
    doc,
    moves,
    stop,
    path: () => entries[current]!.url.pathname,
    settle() {
      expect(moves).toHaveLength(1);
      current += moves.shift()!;
      view.dispatchEvent(new Event("popstate"));
    },
    dispatch(type: string, init: object, prevented = false) {
      const event = Object.assign(new Event(type, { cancelable: true }), init);
      if (prevented) event.preventDefault();
      return view.dispatchEvent(event);
    },
  };
}

test("desktop browser keys share one bounded, asynchronous traversal with the history controls", async () => {
  const app = await open();
  const key = (key: string, repeat = false) => app.dispatch("keydown", { key, repeat });
  expect(key("BrowserBack")).toBe(false);
  expect(key("BrowserForward")).toBe(false);
  app.back();
  app.forward();
  expect(app.moves).toEqual([]);

  app.go("/chat");
  app.go("/settings");
  expect(key("BrowserForward")).toBe(false);
  expect(app.moves).toEqual([]);
  expect(key("BrowserBack")).toBe(false);
  expect(key("BrowserBack", true)).toBe(false);
  app.back();
  app.settle();
  expect(app.path()).toBe("/chat");
  app.doc.activeElement = { closest: () => ({}) };
  expect(key("BrowserBack", true)).toBe(false);
  expect(app.dispatch("keyup", { key: "BrowserBack" })).toBe(false);
  app.doc.activeElement = null;
  expect(app.moves).toEqual([]);

  key("BrowserForward");
  app.settle();
  expect(app.path()).toBe("/settings");
  key("BrowserBack");
  app.settle();
  app.go("/files");
  key("BrowserForward");
  expect(app.moves).toEqual([]);
  expect(app.path()).toBe("/files");
});

test("each side-button gesture steps once and consumes its remaining phases at both bounds", async () => {
  const app = await open();
  app.go("/chat");
  app.go("/settings");
  const click = (button: number, to?: string) => {
    expect(app.dispatch("mousedown", { button })).toBe(false);
    if (to) {
      app.settle();
      expect(app.path()).toBe(to);
    }
    app.doc.activeElement = { closest: () => ({}) };
    expect(app.dispatch("mouseup", { button })).toBe(false);
    expect(app.dispatch("auxclick", { button })).toBe(false);
    app.doc.activeElement = null;
    expect(app.moves).toEqual([]);
  };
  click(3, "/chat");
  click(3, "/agents");
  click(3);
  click(4, "/chat");
  click(4, "/settings");
  click(4);
});

test("restoring a cached window without Navigation API drops the unverified forward branch", async () => {
  const app = await open();
  app.go("/chat");
  app.go("/settings");
  app.back();
  app.settle();
  app.dispatch("pageshow", { persisted: true });
  app.forward();
  expect(app.moves).toEqual([]);
  app.back();
  app.settle();
  expect(app.path()).toBe("/agents");
  app.forward();
  app.settle();
  expect(app.path()).toBe("/chat");
});

test("desktop reserves navigation during editing and dialogs without taking editing shortcuts", async () => {
  const app = await open();
  app.go("/chat");
  expect(app.dispatch("keydown", { key: "ArrowLeft", altKey: true })).toBe(true);
  expect(app.dispatch("keydown", { key: "BrowserBack", isComposing: true })).toBe(true);
  expect(app.dispatch("keydown", { key: "BrowserBack", shiftKey: true })).toBe(true);
  expect(app.dispatch("auxclick", { button: 1 })).toBe(true);
  expect(app.dispatch("keydown", { key: "BrowserBack" }, true)).toBe(false);
  app.doc.activeElement = { closest: () => ({}) };
  expect(app.dispatch("keydown", { key: "a", metaKey: true })).toBe(true);
  expect(app.dispatch("keydown", { key: "ArrowLeft", metaKey: true })).toBe(true);
  expect(app.dispatch("keydown", { key: "Backspace" })).toBe(true);
  for (const [key, button] of [
    ["BrowserBack", 3],
    ["BrowserForward", 4],
  ] as const) {
    expect(app.dispatch("keydown", { key })).toBe(false);
    expect(app.dispatch("keydown", { key, repeat: true })).toBe(false);
    expect(app.dispatch("keyup", { key })).toBe(false);
    expect(app.dispatch("mousedown", { button })).toBe(false);
    app.dispatch("blur", {});
    expect(app.dispatch("mouseup", { button })).toBe(false);
    expect(app.dispatch("auxclick", { button })).toBe(false);
  }
  app.doc.activeElement = null;
  app.doc.querySelector.mockReturnValue({});
  expect(app.dispatch("keydown", { key: "BrowserBack" })).toBe(false);
  expect(app.dispatch("mousedown", { button: 3 })).toBe(false);
  expect(app.moves).toEqual([]);
  app.doc.querySelector.mockReturnValue(null);
  app.stop?.();
  expect(app.dispatch("keydown", { key: "BrowserBack" })).toBe(true);
});

test("the web app leaves hardware navigation to the browser", async () => {
  const app = await open(false);
  expect(app.dispatch("keydown", { key: "BrowserBack" })).toBe(true);
  expect(app.dispatch("mousedown", { button: 3 })).toBe(true);
  expect(app.dispatch("auxclick", { button: 3 })).toBe(true);
  expect(app.moves).toEqual([]);
  app.back();
  expect(app.moves).toEqual([-1]);
});
