import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invitation, inspectInvitation, joinInvitation } from "@/engine/invitation";
import { canConnect, engineFetch, privateOnly, privateOrigin, setPrivateOnly } from "@/engine/network";
import { PrivateNetwork } from "@/shell/private-network";

const lan = "https://192.168.0.9:4680";
const named = "https://office.invalid";
const preview = {
  role: "viewer",
  name: null,
  every: true,
  rooms: [],
  revision: "a".repeat(64),
  expires_at: 123,
};
const request = vi.fn<typeof fetch>();
let storage: Map<string, string>;
beforeEach(() => {
  storage = new Map();
  vi.stubGlobal("localStorage", {
    getItem: (k: string) => storage.get(k) ?? null,
    setItem: (k: string, v: string) => storage.set(k, v),
  });
  vi.stubGlobal(
    "window",
    Object.assign(new EventTarget(), { __CHAUSAR__: { url: "http://127.0.0.1:4680" } }),
  );
  request.mockReset();
  vi.stubGlobal("fetch", request);
});
afterEach(() => vi.unstubAllGlobals());

it("allows literal loopback, private IPv4, shared overlay space and unique local IPv6 only", () => {
  for (const origin of [
    "http://127.0.0.1:4680",
    "http://[::1]",
    lan,
    "https://10.255.1.2",
    "https://172.16.0.1",
    "https://172.31.255.254",
    "https://100.64.0.1",
    "https://100.127.255.254",
    "https://[fc00::1]",
    "https://[fdff:2::a]:4680",
  ])
    expect(privateOrigin(origin), origin).toBe(true);
  for (const origin of [
    named,
    "https://office.local",
    "https://localhost",
    "https://10.0.0.1.invalid",
    "http://10.0.0.2",
    "http://127.1",
    "https://010.0.0.1",
    "https://0.0.0.0",
    "https://172.15.255.255",
    "https://172.32.0.1",
    "https://100.63.0.1",
    "https://100.128.0.1",
    "https://169.254.169.254",
    "https://192.169.0.1",
    "https://[::ffff:c0a8:1]",
    "https://[fe80::1]",
    "https://[2001:db8::1]",
    "https://[::]",
    "https://10.0.0.1@office.invalid",
    "https://name@10.0.0.1",
    lan + "/path",
    lan + "#token=other",
    "ws://10.0.0.1",
    "broken",
  ])
    expect(privateOrigin(origin), origin).toBe(false);
});

it("persists only the desktop choice and keeps the web app on its own rules", async () => {
  expect(privateOnly()).toBe(false);
  expect(renderToStaticMarkup(<PrivateNetwork />)).toContain('aria-checked="false"');
  expect(setPrivateOnly(true)).toBe(true);
  expect(renderToStaticMarkup(<PrivateNetwork />)).toContain('aria-checked="true"');
  expect(canConnect(named)).toBe(false);
  vi.resetModules();
  const fresh = await import("@/engine/network");
  expect(fresh.privateOnly()).toBe(true);
  vi.stubGlobal("window", {});
  expect(renderToStaticMarkup(<PrivateNetwork />)).toBe("");
  expect(canConnect(named)).toBe(true);
  expect(setPrivateOnly(false)).toBe(false);
  vi.stubGlobal("window", { __CHAUSAR__: {} });
  expect(canConnect(named)).toBe(false);
  expect(setPrivateOnly(false)).toBe(true);
  expect(canConnect(named)).toBe(true);
  expect(request).not.toHaveBeenCalled();
});

it("does not show a successful change when the choice cannot be stored", () => {
  setPrivateOnly(true);
  vi.stubGlobal("localStorage", {
    getItem: () => {
      throw new Error();
    },
    setItem: () => {
      throw new Error();
    },
  });
  expect(setPrivateOnly(false)).toBe(false);
  expect(canConnect(named)).toBe(false);
  expect(canConnect(lan)).toBe(true);
});

it("blocks both invitation posts before contact and aborts a public request on opt-in", async () => {
  const ticket = invitation(named + "/pair#code=ABCD-1234")!;
  request.mockResolvedValueOnce(Response.json({ ok: preview }));
  const reviewed = await inspectInvitation(ticket);
  const signal = request.mock.calls[0]![1]!.signal!;
  expect(signal.aborted).toBe(false);
  setPrivateOnly(true);
  expect(signal.aborted).toBe(true);
  await expect(joinInvitation(ticket, reviewed)).rejects.toThrow("route");
  await expect(inspectInvitation(ticket)).rejects.toThrow("route");
  await expect(engineFetch(named, "/files/example")).rejects.toThrow("route");
  await expect(engineFetch(lan, "@office.invalid/file")).rejects.toThrow("route");
  expect(request).toHaveBeenCalledTimes(1);
});

it("keeps review separate from redemption, pins the reviewed origin and refuses redirects", async () => {
  setPrivateOnly(true);
  const ticket = invitation(lan + "/pair#code=ABCD-1234")!;
  request.mockResolvedValueOnce(Response.json({ ok: preview }));
  const reviewed = await inspectInvitation(ticket);
  expect(request).toHaveBeenCalledTimes(1);
  expect(request.mock.calls[0]![0]).toBe(lan + "/api/pair/preview");
  request.mockResolvedValueOnce(Response.json({ ok: { role: "viewer", token: "example" } }));
  await expect(joinInvitation(ticket, reviewed)).resolves.toBe("example");
  expect(request.mock.calls[1]![0]).toBe(lan + "/api/pair");
  expect(JSON.parse(String(request.mock.calls[1]![1]!.body))).toMatchObject({ revision: preview.revision });
  await engineFetch(lan, "/files", { method: "POST", redirect: "follow" });
  for (const [, options] of request.mock.calls) {
    expect(options).toMatchObject({ redirect: "error", credentials: "omit", referrerPolicy: "no-referrer" });
  }
});

it("retires in-flight public requests when a second window changes the choice", async () => {
  vi.resetModules();
  const other = await import("@/engine/network");
  request.mockResolvedValueOnce(Response.json({ ok: true }));
  await other.engineFetch(named, "/files/example");
  const signal = request.mock.calls[0]![1]!.signal!;
  setPrivateOnly(true);
  const [key] = storage.keys();
  window.dispatchEvent(Object.assign(new Event("storage"), { key }));
  expect(signal.aborted).toBe(true);
  expect(other.canConnect(lan)).toBe(true);
});
