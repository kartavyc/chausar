import { readFileSync } from "node:fs";
import { runInNewContext } from "node:vm";
import { afterEach, expect, test, vi } from "vitest";

const here = { id: "127.0.0.1:4680", name: "This computer", url: "http://127.0.0.1:4680", token: "own-key" };
const studio = { id: "studio.example", name: "Studio", url: "https://studio.example", token: "studio-key" };
const office = { id: "127.0.0.1:9001", name: "Office", url: "http://127.0.0.1:9001", token: "office-key" };
type Computer = typeof here;
const shellFor = (c: Computer) => ({ url: c.url, token: c.token, name: c.name, platform: "desktop" });

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

/** What the desktop's windows share: storage, locks, channels and, on macOS, one frame. */
function desktop(prefs: object, computers: Computer[] = [here, studio], current = here) {
  const kept = new Map([
    ["chausar.prefs", JSON.stringify(prefs)],
    ["chausar.servers", JSON.stringify({ current: current.id, servers: computers })],
  ]);
  const storage = {
    getItem: (name: string) => kept.get(name) ?? null,
    setItem: (name: string, value: string) => void kept.set(name, value),
    removeItem: (name: string) => void kept.delete(name),
  };
  const locks = new Set<{ name: string; owner: number }>();
  const channels = new Set<{ name: string; owner: number; hear: (() => void)[] }>();
  const frame = { theme: undefined as string | null | undefined, calls: 0, refuses: false };
  let windows = 0;

  async function open({ shell = shellFor(here) as object | null, search = "", bridge = true } = {}) {
    vi.resetModules();
    const owner = ++windows;
    const root = { dataset: {} as Record<string, string>, style: { setProperty() {}, removeProperty() {} } };
    const heard = new Map<string, ((event: unknown) => void)[]>();
    const setTheme = async (theme: string | null) => {
      frame.calls++;
      if (frame.refuses) throw new Error("window.set_theme not allowed");
      frame.theme = theme;
    };
    const view = {
      __CHAUSAR__: shell ?? undefined,
      __TAURI__: bridge ? { window: { getCurrentWindow: () => ({ setTheme }) } } : {},
      location: new URL(`http://tauri.localhost/${search}`),
      history: { state: null, replaceState() {} },
      matchMedia: () => ({ matches: false, addEventListener() {} }),
      addEventListener: (type: string, f: (event: unknown) => void) =>
        heard.set(type, [...(heard.get(type) ?? []), f]),
    };
    vi.stubGlobal("window", view);
    vi.stubGlobal("document", { documentElement: root });
    vi.stubGlobal("localStorage", storage);
    vi.stubGlobal("sessionStorage", { getItem: () => null, removeItem() {} });
    vi.stubGlobal("navigator", {
      locks: {
        request(name: string, _: object, run: () => Promise<void>) {
          const lock = { name, owner };
          return Promise.resolve().then(async () => {
            locks.add(lock);
            await run();
            locks.delete(lock);
          });
        },
        query: async () => ({ held: [...locks].map(({ name }) => ({ name })) }),
      },
    });
    vi.stubGlobal(
      "BroadcastChannel",
      class {
        hear: (() => void)[] = [];
        owner = owner;
        constructor(public name: string) {
          channels.add(this);
        }
        addEventListener(_: string, f: () => void) {
          this.hear.push(f);
        }
        postMessage() {
          for (const other of channels)
            if (other !== this && other.name === this.name) setTimeout(() => other.hear.forEach((f) => f()));
        }
      },
    );
    const { watchPrefs, chooseTheme, chooseColors, prefs } = await import("@/kit/prefs");
    const { colorsFor, themeFor } = await import("@/kit/appearance");
    const computers = await import("@/engine/servers");
    computers.boot();
    watchPrefs();
    await settle();
    return {
      chooseTheme,
      chooseColors,
      prefs,
      colors: () => colorsFor(prefs.get()),
      theme: () => themeFor(prefs.get()),
      computers,
      shown: () => root.dataset.theme,
      emit: (type: string, event: object = {}) => heard.get(type)?.forEach((f) => f(event)),
      close() {
        for (const lock of locks) if (lock.owner === owner) locks.delete(lock);
        for (const channel of channels) if (channel.owner === owner) channels.delete(channel);
      },
    };
  }
  return { open, frame, kept, saved: () => JSON.parse(kept.get("chausar.prefs")!) };
}

const settle = async () => {
  for (let i = 0; i < 4; i++) await new Promise((done) => setTimeout(done));
};

test("the old choice covers every computer until one is given its own", async () => {
  const device = desktop({ theme: "dark", textScale: 1.12 });
  const window = await device.open();
  expect(window.shown()).toBe("dark");
  window.computers.selectComputer(studio);
  expect(window.shown()).toBe("dark");

  window.chooseTheme("light");
  expect(window.shown()).toBe("light");
  window.computers.selectComputer(here);
  expect(window.shown()).toBe("dark");
  expect(device.saved()).toMatchObject({
    theme: "dark",
    textScale: 1.12,
    themes: { "https://studio.example": "light" },
  });

  window.chooseTheme("system");
  const again = await device.open();
  expect(again.shown()).toBe("light");
  again.computers.selectComputer(studio);
  expect(again.shown()).toBe("light");
  expect(device.saved().themes).toEqual({
    "this-computer": "system",
    "https://studio.example": "light",
  });
  expect(device.kept.get("chausar.prefs")).not.toMatch(/own-key|studio-key/);
});

test("this computer keeps its choice on a new port, apart from another engine on it", async () => {
  const moved = { ...here, id: "127.0.0.1:51000", url: "http://127.0.0.1:51000" };
  const device = desktop({ theme: "light" }, [here, office]);
  const window = await device.open();
  window.chooseTheme("dark");
  window.computers.selectComputer(office);
  expect(window.shown()).toBe("light");

  const again = await device.open({ shell: shellFor(moved) });
  expect(again.shown()).toBe("dark");
  expect(Object.keys(device.saved().themes)).toEqual(["this-computer"]);
});

test("another window switching computers or choosing is followed", async () => {
  const device = desktop({ theme: "light", themes: { "https://studio.example": "dark" } });
  const window = await device.open({ search: "?compact=1" });
  expect(window.shown()).toBe("light");

  device.kept.set("chausar.servers", JSON.stringify({ current: studio.id, servers: [here, studio] }));
  window.emit("storage", { key: "chausar.servers" });
  expect(window.shown()).toBe("dark");

  device.kept.set("chausar.prefs", JSON.stringify({ theme: "light", themes: {} }));
  window.emit("storage", { key: "chausar.prefs" });
  expect(window.shown()).toBe("light");
});

test("a delayed storage event cannot roll back another computer or unrelated settings", async () => {
  const device = desktop({ theme: "light" });
  const first = await device.open();
  const second = await device.open();
  second.computers.selectComputer(studio);
  second.chooseTheme("dark");
  second.chooseColors({ chatBackground: "#112233", palette: { name: "Studio", accent: "#abbbee" } });
  second.prefs.set((p) => ({ ...p, textScale: 1.12 }));
  // The first window hasn't had a storage event yet.
  first.chooseTheme("system");
  first.chooseColors({ logoColor: "#aa1122" });
  expect(device.saved()).toMatchObject({
    themes: { "this-computer": "system", [studio.url]: "dark" },
    textScale: 1.12,
    logoColor: "#aa1122",
  });
  expect(device.saved().serverColors).toEqual({
    [studio.url]: {
      bubbleStyle: "filled",
      chatBackground: "#112233",
      palette: { name: "Studio", accent: "#abbbee" },
    },
  });
  expect(first.colors().chatBackground).toBeUndefined();
  second.emit("pageshow", { persisted: true });
  expect(second.prefs.get().logoColor).toBe("#aa1122");
  expect(second.colors().logoColor).toBeUndefined();
  expect(first.computers.selectComputer(studio)).toBe(true);
  expect(first.theme()).toBe("dark");
  expect(first.colors().palette?.name).toBe("Studio");
  second.chooseTheme("light");
  first.emit("focus");
  expect(first.theme()).toBe("light");
});

test("a blocked or disconnected window cannot write a fallback for other computers", async () => {
  const device = desktop({ theme: "dark", logoColor: "#ff0000" });
  const view = await device.open();
  view.computers.selectComputer(studio);
  const { setPrivateOnly } = await import("@/engine/network");
  setPrivateOnly(true);
  expect(view.shown()).toBe("light");
  expect(view.colors().logoColor).toBeUndefined();
  view.chooseTheme("light");
  view.chooseColors({ logoColor: "#00ff00" });
  setPrivateOnly(false);
  expect(view.shown()).toBe("dark");
  view.computers.windowComputer.set({ disconnected: true });
  view.chooseTheme("system");
  view.chooseColors({ logoColor: "#0000ff" });
  expect(device.saved()).toMatchObject({ theme: "dark", logoColor: "#ff0000" });
  expect(device.saved().themes).toBeUndefined();
  expect(device.saved().serverColors).toBeUndefined();
});

test("a remembered colour does not grant trust to a link for a forgotten computer", async () => {
  const device = desktop({ themes: { "this-computer": "light", [studio.url]: "dark" } }, [here]);
  const view = await device.open({ search: "#server=https://studio.example&token=fixture" });
  expect(view.computers.asked.get().link?.url).toBe(studio.url);
  expect(view.computers.servers.get().servers).toEqual([here]);
  expect(view.theme()).toBe("light");
  view.computers.answerAsked(false);
  view.chooseTheme("system");
  expect(device.saved().themes).toEqual({ "this-computer": "system", [studio.url]: "dark" });
  expect(device.kept.get("chausar.prefs")).not.toContain("fixture");
});

test("a malformed saved address cannot become a preference key", async () => {
  const invalid = { ...studio, url: "https://user:fixture@studio.example/private?key=foo#bar" };
  const device = desktop({ theme: "system" }, [here, invalid]);
  const view = await device.open();
  view.computers.selectComputer(invalid);
  view.chooseTheme("dark");
  view.chooseColors({ logoColor: "#ffaa00" });
  expect(device.saved().themes).toBeUndefined();
  expect(device.saved().serverColors).toBeUndefined();
  expect(device.kept.get("chausar.prefs")).not.toContain("fixture");
});

test("a browser, which already has storage for each engine, saves as before", async () => {
  const device = desktop({ theme: "dark" });
  const window = await device.open({ shell: null, bridge: false });
  window.chooseTheme("light");
  expect(window.shown()).toBe("light");
  expect(device.saved()).toMatchObject({ theme: "light" });
  expect(device.saved()).not.toHaveProperty("themes");
});

test("the frame is forced only while every open window wants the same light or dark", async () => {
  const themes = { "this-computer": "dark", "https://studio.example": "light" };
  const device = desktop({ theme: "system", themes });
  const first = await device.open();
  expect(device.frame.theme).toBe("dark");
  const second = await device.open();
  expect(device.frame.theme).toBe("dark");

  second.computers.selectComputer(studio);
  await settle();
  expect(second.shown()).toBe("light");
  expect(device.frame.theme).toBeNull();

  second.chooseTheme("dark");
  await settle();
  expect(device.frame.theme).toBe("dark");

  second.chooseTheme("system");
  await settle();
  expect(device.frame.theme).toBeNull();

  second.close();
  first.emit("focus");
  await settle();
  expect(device.frame.theme).toBe("dark");

  const calls = device.frame.calls;
  first.prefs.set((p) => ({ ...p, sidebarWidth: 250 }));
  await settle();
  expect(device.frame.calls).toBe(calls);
});

test("a shell that refuses or has no window bridge leaves every page as chosen", async () => {
  const refused = desktop({ theme: "dark" });
  refused.frame.refuses = true;
  const window = await refused.open();
  expect(window.shown()).toBe("dark");
  expect(refused.frame.calls).toBe(1);
  window.chooseTheme("light");
  await settle();
  expect(window.shown()).toBe("light");
  expect(refused.frame.calls).toBe(2);

  const older = desktop({ theme: "dark" });
  expect((await older.open({ bridge: false })).shown()).toBe("dark");
  expect(older.frame.calls).toBe(0);
});

test("the first paint agrees with the app about each window's computer", () => {
  const html = readFileSync(new URL("../../index.html", import.meta.url), "utf8");
  expect(html).toContain('<script src="/appearance.js"></script>');
  const script = readFileSync(new URL("../../public/appearance.js", import.meta.url), "utf8");
  const paint = (
    current: Computer,
    { search = "", shell = true, themes = {}, login = "", blocked = false } = {},
  ) => {
    const root = { dataset: {} as Record<string, string> };
    const saved: Record<string, object> = {
      "chausar.prefs": { theme: "light", themes },
      "chausar.servers": {
        current: current.id,
        servers: [here, login ? { ...studio, login: { key: "studio-login", number: 1 } } : studio],
      },
    };
    runInNewContext(script, {
      localStorage: {
        getItem: (name: string) =>
          name === "chausar.desktop.privateOnly" ? (blocked ? "on" : null) : JSON.stringify(saved[name]),
      },
      sessionStorage: { getItem: (name: string) => (name === "chausar.window-login" ? login : null) },
      window: { __CHAUSAR__: shell ? shellFor(here) : undefined },
      document: { documentElement: root },
      location: new URL(`http://tauri.localhost/${search}`),
      matchMedia: () => ({ matches: false }),
      URL,
      URLSearchParams,
    });
    return root.dataset.theme;
  };
  const mine = { "this-computer": "dark" };
  const theirs = { "https://studio.example": "dark" };
  expect(paint(studio, { themes: mine })).toBe("dark");
  expect(paint(studio, { themes: theirs })).toBe("light");
  expect(paint(studio, { themes: theirs, search: "?compact=1" })).toBe("dark");
  expect(paint(here, { themes: mine, search: "?compact=1" })).toBe("dark");
  expect(paint(here, { themes: mine, shell: false })).toBe("light");
  expect(paint(here, { themes: theirs, login: "studio-login" })).toBe("dark");
  expect(paint(here, { themes: theirs, login: "studio-login", blocked: true })).toBe("light");
  expect(paint(here, { themes: mine, login: "forgotten" })).toBe("light");
  expect(paint(studio, { themes: theirs, search: "?compact=1", login: "studio-login" })).toBe("light");
  expect(paint(studio, { themes: theirs, search: "#server=https://studio.example&token=fixture" })).toBe(
    "light",
  );
});
