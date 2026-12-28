import { afterEach, expect, it, vi } from "vitest";

const host = { url: "http://127.0.0.1:4680", token: "fixture-local", platform: "desktop" };
const remote = { url: "https://remote.example.test", token: "fixture-remote" };
const rememberHere = vi.hoisted(() => vi.fn());

vi.mock("@/engine", () => ({ rememberHere, workspaceHere: () => "previous" }));

async function openWindow(
  launch?: { workspace?: unknown; screen?: unknown },
  { native = true, path = "/" } = {},
) {
  vi.resetModules();
  const storage = new Map<string, string>();
  const view = {
    __CHAUSAR__: host,
    __CHAUSAR_TRAY_WINDOW__: native,
    __CHAUSAR_TRAY__: launch,
    __CHAUSAR_SCREEN_PICKER__: true,
    __CHAUSAR_TRAY_SCREEN__: false,
    __CHAUSAR_SCREEN__: undefined,
    __TAURI__: { core: { invoke: vi.fn() } },
    addEventListener: () => {},
    location: new URL(path, "tauri://localhost"),
    history: {
      state: {} as unknown,
      replaceState(state: unknown, _title: string, to?: string): void {
        if (to) view.location = new URL(to, view.location);
        this.state = state;
      },
      pushState(state: unknown, title: string, to: string): void {
        this.replaceState(state, title, to);
      },
    },
  };
  vi.stubGlobal("localStorage", {
    getItem: (key: string) => storage.get(key) ?? null,
    setItem: (key: string, value: string) => storage.set(key, value),
    removeItem: (key: string) => storage.delete(key),
  });
  vi.stubGlobal("window", view);
  const { addServer, boot, currentServer, servers, openServer, removeServer } =
    await import("@/engine/servers");
  addServer(remote);
  const { openDesktopTray } = await import("@/shell/desktop-tray");
  return { view, boot, currentServer, servers, openDesktopTray, openServer, removeServer };
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

it("opens the selected workspace on the host without switching the other windows", async () => {
  const tray = await openWindow({ workspace: "selected" });
  tray.boot({ windowOnly: true });
  tray.openDesktopTray();
  tray.openDesktopTray();

  expect(tray.currentServer(tray.servers.get())).toMatchObject({ url: host.url, token: host.token });
  expect(tray.servers.get().current).toBe("remote.example.test");
  expect(rememberHere.mock.calls).toEqual([["127.0.0.1:4680", "selected"]]);
  expect(tray.view.location.pathname).toBe("/settings/computer");
  expect(tray.view.location.searchParams.get("computer")).toMatch(/^result-/);
  expect(tray.view.location.href).not.toContain("selected");
});

it("opens a manual screen question and never starts a capture or takes shortcut pixels", async () => {
  const tray = await openWindow({ screen: true });
  tray.boot({ windowOnly: true });
  tray.openDesktopTray();
  expect(tray.view.location.pathname).toBe("/chat/new");
  expect(tray.view.__CHAUSAR_TRAY_SCREEN__).toBe(true);
  expect(tray.view.__CHAUSAR_SCREEN__).toBeUndefined();
  expect(tray.view.__TAURI__.core.invoke).not.toHaveBeenCalled();
});

it("ignores links, invalid workspace IDs and native requests on a different engine", async () => {
  const link = await openWindow(undefined, { native: false, path: "/?workspace=selected&screen=true" });
  link.openDesktopTray();
  expect(link.view.location.pathname).toBe("/");
  expect(link.view.__CHAUSAR_TRAY_SCREEN__).toBe(false);
  const invalid = await openWindow({ workspace: "../other" });
  invalid.boot({ windowOnly: true });
  invalid.openDesktopTray();
  expect(invalid.view.location.pathname).toBe("/");
  const other = await openWindow({ workspace: "selected" });
  other.openDesktopTray();
  expect(other.view.location.pathname).toBe("/");
  expect(rememberHere).not.toHaveBeenCalled();
});

it.each(["switch", "revoke"])("ends the screen prompt on a login %s", async (change) => {
  const tray = await openWindow({ screen: true });
  tray.boot({ windowOnly: true });
  tray.openDesktopTray();
  expect(tray.view.__CHAUSAR_TRAY_SCREEN__).toBe(true);
  if (change === "switch") tray.openServer("remote.example.test");
  else tray.removeServer("127.0.0.1:4680");
  expect(tray.view.__CHAUSAR_TRAY_SCREEN__).toBeUndefined();
  tray.boot({ windowOnly: true });
  tray.openDesktopTray();
  expect(tray.view.__CHAUSAR_TRAY_SCREEN__).toBeUndefined();
  expect(tray.view.__TAURI__.core.invoke).not.toHaveBeenCalled();
});

it("never falls back to another destination or replays a failed screen request", async () => {
  for (const launch of [{ screen: true, workspace: "selected" }, { screen: true }]) {
    const tray = await openWindow(launch);
    tray.boot({ windowOnly: true });
    tray.view.__CHAUSAR_SCREEN_PICKER__ = false;
    tray.openDesktopTray();
    tray.view.__CHAUSAR_SCREEN_PICKER__ = true;
    tray.openDesktopTray();
    expect(tray.view.location.pathname).toBe("/");
    expect(tray.view.__CHAUSAR_TRAY_SCREEN__).toBe(false);
    expect(tray.view.__TAURI__.core.invoke).not.toHaveBeenCalled();
    expect(rememberHere).not.toHaveBeenCalled();
  }
});
