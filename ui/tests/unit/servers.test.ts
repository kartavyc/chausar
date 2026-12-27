import { beforeEach, describe, expect, it, vi } from "vitest";

const HOME = "http://127.0.0.1:4680";
const EVIL = "https://evil.example";
let gone: string[];
/** A page that came from `origin`, with nothing saved yet. */
async function page(origin: string, shell?: { url: string; token: string }) {
  vi.resetModules();
  gone = [];
  const saved = new Map<string, string>();
  vi.stubGlobal("localStorage", {
    getItem: (k: string) => saved.get(k) ?? null,
    setItem: (k: string, v: string) => saved.set(k, v),
    removeItem: (k: string) => saved.delete(k),
  });
  vi.stubGlobal("window", {
    __CHAUSAR__: shell,
    addEventListener: () => {},
    location: { origin, href: `${origin}/`, assign: (u: string | URL) => gone.push(String(u)) },
  });
  return import("@/engine/servers");
}

describe("a link with a key in it", () => {
  let s: Awaited<ReturnType<typeof page>>;
  const open = () => s.currentServer(s.servers.get());
  beforeEach(async () => {
    s = await page(HOME);
    s.takeLink(`${HOME}/#token=mine`);
  });

  it("is used as it is only for the engine the page came from", () => {
    expect(open()).toMatchObject({ url: HOME, token: "mine" });
    expect(s.takeLink(`${HOME}/#token=new&server=${HOME}`)).toBe("taken");
    expect(open()?.token).toBe("new");
  });
  it("calls only our own engine this computer", () => {
    expect(open()?.name).toBe("This computer");
    expect(s.addServer({ url: "http://127.0.0.1:4681", token: "x" }, false).name).toBe("127.0.0.1:4681");
  });
  it("never switches to another engine by itself", () => {
    for (const link of [
      `${HOME}/#token=x&server=${EVIL}`,
      `${EVIL}/#token=x`,
      `${HOME}/#token=x&server=http://127.0.0.1:4681`,
      `${HOME}/#token=x&server=${HOME}@evil.example`,
    ]) {
      expect(s.takeLink(link)).toBe("asks");
      expect(open()).toMatchObject({ url: HOME, token: "mine" });
      expect(s.servers.get().servers).toHaveLength(1);
      expect(gone).toEqual([]);
    }
    expect(s.asked.get().link?.url).toBe("http://evil.example");
  });
  it("is forgotten on a no, and on a yes opens the other one at its own address", () => {
    s.takeLink(`${HOME}/#token=x&server=${EVIL}`);
    s.answerAsked(false);
    expect(gone).toEqual([]);
    s.takeLink(`${HOME}/#token=x&server=${EVIL}`);
    s.answerAsked(true);
    expect(gone).toEqual([`${EVIL}/#token=x`]);
    expect(open()).toMatchObject({ url: HOME, token: "mine" });
  });
  it("asks before a pairing page elsewhere too, and takes no other kind of address", () => {
    expect(s.takePairLink(new URL(`${EVIL}/pair#code=4ZQE-WSVK`))).toBe(true);
    expect(gone).toEqual([]);
    expect(s.asked.get().link?.url).toBe(EVIL);
    expect(s.takeLink(`${HOME}/#token=x&server=javascript:alert(1)`)).toBeNull();
    expect(s.takeLink(`${HOME}/#server=${EVIL}`)).toBeNull();
  });
  it("cannot be switched by what was saved either", () => {
    s.servers.set({
      current: "evil.example",
      servers: [...s.servers.get().servers, { id: "evil.example", name: "x", url: EVIL, token: "x" }],
    });
    expect(open()?.url).toBe(HOME);
  });
});

it("the desktop window may hold several engines, and still asks first", async () => {
  const s = await page("tauri://localhost", { url: HOME, token: "mine" });
  s.addServer({ url: HOME, token: "mine" });
  expect(s.takeLink(`${EVIL}/#token=x`)).toBe("asks");
  expect(s.currentServer(s.servers.get())?.url).toBe(HOME);
  s.answerAsked(true);
  expect(s.currentServer(s.servers.get())?.url).toBe(EVIL);
  expect(gone).toEqual([]);
});

it("checks desktop token and pair links again at consent, never opening a pairing page outside review", async () => {
  const s = await page("tauri://localhost", { url: HOME, token: "mine" });
  const { setPrivateOnly } = await import("@/engine/network");
  const local = s.addServer({ url: HOME, token: "mine" });
  expect(s.takeLink(`${HOME}/#token=example&server=${EVIL}`)).toBe("asks");
  setPrivateOnly(true);
  s.answerAsked(true);
  expect(s.takePairLink(new URL(`${EVIL}/pair#code=ABCD-1234`))).toBe(true);
  s.answerAsked(true);
  expect(gone).toEqual([]);
  expect(s.servers.get().servers).toEqual([local]);
  const other = "https://10.0.0.8";
  expect(s.takeLink(`${other}/#token=example`)).toBe("asks");
  expect(s.currentServer(s.servers.get())).toEqual(local);
  s.answerAsked(true);
  expect(s.currentServer(s.servers.get())?.url).toBe(other);
});

it("blocks saved and window choices in place without silently switching identity or erasing logins", async () => {
  const s = await page("tauri://localhost", { url: HOME, token: "mine" });
  const { setPrivateOnly } = await import("@/engine/network");
  const local = s.addServer({ url: HOME, token: "mine" });
  const remote = s.addServer({ url: EVIL, token: "remote" }, false);
  expect(s.selectComputer(remote)).toBe(true);
  setPrivateOnly(true);
  expect(s.currentServer(s.servers.get())).toBeNull();
  expect(s.selectComputer(remote)).toBe(false);
  s.openServer(local.id);
  s.openServer(remote.id);
  expect(s.currentServer(s.servers.get())).toEqual(local);
  expect(s.servers.get().servers).toContainEqual(remote);
  setPrivateOnly(false);
  s.openServer(remote.id);
  expect(s.currentServer(s.servers.get())).toEqual(remote);
  setPrivateOnly(true);
  expect(s.currentServer(s.servers.get())).toBeNull();
});
