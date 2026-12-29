import { afterEach, expect, it, vi } from "vitest";

const shell = { url: "http://127.0.0.1:4661", token: "fixture-native", platform: "desktop" };
const first = { url: "http://127.0.0.1:4662", token: "fixture-member-one" };
const second = { url: first.url, token: "fixture-member-two" };
const storage = () => {
  const values = new Map<string, string>();
  return {
    getItem: (k: string) => values.get(k) ?? null,
    setItem: (k: string, v: string) => values.set(k, v),
    removeItem: (k: string) => values.delete(k),
    values,
  };
};
const savedKey = "chausar.servers";

async function desktop() {
  const disk = storage();
  vi.stubGlobal("localStorage", disk);
  const session = storage();
  async function load(tab = session, path = "/", tray = false) {
    vi.resetModules();
    const events = new EventTarget();
    const location = Object.assign(new URL(path, "http://tauri.localhost"), { replace: vi.fn() });
    vi.stubGlobal("window", Object.assign(events, { location, __CHAUSAR__: shell }));
    vi.stubGlobal("sessionStorage", tab);
    const api = await import("@/engine/servers");
    api.boot({ windowOnly: tray });
    const read = () => api.currentServer(api.servers.get());
    const changed = () =>
      events.dispatchEvent(Object.assign(new Event("storage"), { key: savedKey, storageArea: disk }));
    return { ...api, read, changed, location, events };
  }
  const a = await load();
  const old = a.addServer(first);
  return { a, old, session, disk, load };
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.resetModules();
});

it("keeps ordinary replacement in its original slot and rejects a stale chooser or invitation", async () => {
  const { a, old } = await desktop();
  const before = a.servers.get();
  const replaced = a.addServer(second);
  expect(replaced.id).toBe(old.id);
  expect(a.read()).toEqual(replaced);
  expect(a.servers.get().servers).toHaveLength(2);
  expect(a.openServer(old)).toBe(false);
  a.removeServer(old);
  expect(a.read()).toEqual(replaced);
  expect(a.addSeparateLogin({ ...first, token: "fixture-third" }, before)).toBe(false);
  expect(a.location.replace).not.toHaveBeenCalled();
});

it("separates only a different paired credential on the same non-native origin", async () => {
  const { a, old, session, load } = await desktop();
  const original = a.servers.get();
  for (const link of [
    first,
    shell,
    { ...second, url: "https://127.0.0.1:4662" },
    { ...second, url: "https://other.example" },
  ])
    expect(a.addSeparateLogin(link, original)).toBe(false);
  expect(a.addSeparateLogin(second, original)).toBe(true);
  expect(a.location.replace).toHaveBeenCalledWith("/");
  const [one, two] = a.loginsAt(a.servers.get(), first.url);
  expect(one?.id).toBe(old.id);
  expect(two?.id).not.toBe(old.id);
  expect(one?.login?.number).toBe(1);
  expect(two?.login?.number).toBe(2);
  expect(JSON.stringify([one?.id, two?.id, one?.name, two?.name, ...session.values])).not.toContain(
    "fixture",
  );
  expect(a.read()).toEqual(one);
  expect(a.selectComputer(two!)).toBe(false);
  const b = await load();
  expect(b.read()).toEqual(two);
  expect(b.selectComputer(one!)).toBe(false);
  expect(b.openServer(one!)).toBe(true);
  const c = await load();
  expect(c.read()).toEqual(one);
  c.removeServer(two!);
  expect(c.read()).toEqual(one);
  expect(c.openServer(two!)).toBe(false);
  c.removeServer(one!);
  expect(c.read()).toBeNull();
  const afterForget = await load();
  expect(afterForget.read()).toBeNull();
  expect(afterForget.openServer(new URL(shell.url).host)).toBe(true);
  expect(afterForget.read()?.token).toBe(shell.token);
});

it("a different window, dock or tray never inherits the choice and removal cannot fall through", async () => {
  const { a, load, disk } = await desktop();
  expect(a.addSeparateLogin(second, a.servers.get())).toBe(true);
  const b = await load();
  const active = b.read()!;
  expect(active.token).toBe(second.token);
  for (const path of ["/", "/?compact=1", "/tray"]) {
    const other = await load(storage(), path, path === "/tray");
    expect(other.read()?.token).toBe(shell.token);
    b.changed();
    expect(b.read()).toEqual(active);
  }
  const saved = b.servers.get();
  disk.setItem(
    savedKey,
    JSON.stringify({ ...saved, servers: saved.servers.filter((s) => s.id !== active.id) }),
  );
  expect(b.openServer(active)).toBe(false);
  expect(b.addSeparateLogin({ ...first, token: "fixture-third" }, saved)).toBe(false);
  b.changed();
  expect(b.read()).toBeNull();
  expect(b.selectComputer(active)).toBe(false);
  expect(b.loginsAt(b.servers.get(), first.url)).toHaveLength(1);
});

it("a normal reconnection replaces only the original login, without reusing its state", async () => {
  const { a, load } = await desktop();
  a.addSeparateLogin(second, a.servers.get());
  const b = await load();
  const other = b.read()!;
  const original = b.loginsAt(b.servers.get(), first.url)[0]!;
  const replacement = b.addServer({ ...first, token: "fixture-new" }, false);
  expect(replacement.id).not.toBe(original.id);
  expect(b.openServer(original)).toBe(false);
  expect(b.loginsAt(b.servers.get(), first.url)).toEqual([replacement, other]);
  expect(b.read()).toEqual(other);
  b.removeServer(replacement);
  expect(b.read()).toEqual(other);
});

it("a browser and a blocked network never get the desktop opt-in", async () => {
  const { a } = await desktop();
  const link = { url: "https://team.example", token: "fixture-public" };
  a.addServer(link);
  const before = a.servers.get();
  const { setPrivateOnly } = await import("@/engine/network");
  setPrivateOnly(true);
  expect(a.addSeparateLogin({ ...link, token: second.token }, before)).toBe(false);
  delete window.__CHAUSAR__;
  expect(a.addSeparateLogin(second, before)).toBe(false);
  expect(a.servers.get()).toEqual(before);
});

it("does not resume a cached page after the window chose a different member", async () => {
  const { a, load } = await desktop();
  a.addSeparateLogin(second, a.servers.get());
  const b = await load();
  vi.stubGlobal("document", { documentElement: { hidden: false } });
  const restore = (type: string) =>
    b.events.dispatchEvent(Object.assign(new Event(type), { persisted: true }));
  restore("pagehide");
  expect(document.documentElement.hidden).toBe(true);
  restore("pageshow");
  expect(document.documentElement.hidden).toBe(false);
  restore("pagehide");
  b.openServer(b.loginsAt(b.servers.get(), first.url)[0]!);
  b.location.replace.mockClear();
  restore("pageshow");
  expect(document.documentElement.hidden).toBe(true);
  expect(b.location.replace).toHaveBeenCalledWith("/");
});

it("a recovered desk or dock waits for a choice without changing another window's computer", async () => {
  const { a, old, load, disk } = await desktop();
  const before = disk.getItem(savedKey);
  for (const path of ["/?recover=1", "/?compact=1&recover=1"]) {
    const recovered = await load(storage(), path);
    expect(recovered.read()).toBeNull();
    expect(recovered.selectComputer(old)).toBe(true);
    expect(recovered.read()).toEqual(old);
    expect(disk.getItem(savedKey)).toBe(before);
    a.changed();
    expect(a.read()).toEqual(old);
  }
});

it("uses only this window's separated login on recovery and stops on stale credentials", async () => {
  const { a, session, load, disk } = await desktop();
  a.addSeparateLogin(second, a.servers.get());
  const b = await load(session, "/?recover=1");
  const active = b.read()!;
  expect(active.token).toBe(second.token);
  expect(b.loginStillSaved(active)).toBe(true);
  const saved = b.servers.get();
  disk.setItem(
    savedKey,
    JSON.stringify({ ...saved, servers: saved.servers.filter((s) => s.id !== active.id) }),
  );
  expect(b.loginStillSaved(active)).toBe(false);
  expect(b.openServer(active)).toBe(false);
  expect((await load(session, "/?recover=1")).read()).toBeNull();
  expect((await load(storage(), "/?recover=1")).read()).toBeNull();
});

it("rebinds the installed host in place without moving a remote window or reloading its route", async () => {
  const { a, old } = await desktop();
  expect(a.selectComputer(old)).toBe(true);
  const moved = { ...shell, url: "http://127.0.0.1:4663" };
  window.__CHAUSAR_RELINK__!(moved);
  expect(a.read()).toEqual(old);
  expect(a.loginStillSaved({ ...old, token: moved.token })).toBe(false);
  expect(a.selectComputer(a.servers.get().servers.find((s) => s.url === moved.url)!)).toBe(true);
  window.__CHAUSAR_RELINK__!(shell);
  expect(a.read()?.url).toBe(shell.url);
  expect(a.location.replace).not.toHaveBeenCalled();
});

it("refreshes a webview's stale injected address only from the native engine command", async () => {
  const { a } = await desktop();
  const invoke = vi.fn().mockResolvedValue({ url: "http://127.0.0.1:4800", token: "fixture-new" });
  Object.assign(window, { __TAURI__: { core: { invoke } } });
  await a.refreshDesktop();
  expect(invoke).not.toHaveBeenCalled();
  window.__CHAUSAR_NATIVE__ = true;
  await a.refreshDesktop();
  expect(invoke).toHaveBeenCalledWith("engine");
  expect(window.__CHAUSAR__).toMatchObject({ url: "http://127.0.0.1:4800", token: "fixture-new" });
});

it("never moves a recovered window when another window boots or replaces the login", async () => {
  const { old, load } = await desktop();
  const a = await load(storage(), "/?recover=1");
  expect(a.selectComputer(old)).toBe(true);
  const other = await load(storage());
  a.changed();
  expect(a.read()).toEqual(old);
  expect(other.read()?.url).toBe(shell.url);
  other.addServer(second);
  expect(a.loginStillSaved(old)).toBe(false);
  a.changed();
  expect(a.read()).toBeNull();
  expect(other.read()?.token).toBe(second.token);
});
