import { beforeEach, afterEach, it, expect, vi } from "vitest";
import { setPrivateOnly } from "@/engine/network";
import { Engine } from "@/engine/client";

// An in-process transport with a controllable handshake and delivery. No real servers.
class Socket {
  static OPEN = 1;
  readyState = 1;
  onopen?: () => void;
  onmessage?: (m: { data: string }) => void;
  onclose?: () => void;
  sent: string[] = [];
  constructor(readonly url: string) {
    sockets.push(this);
  }
  send(frame: string) {
    this.sent.push(frame);
  }
  receive(frame: unknown) {
    this.onmessage?.({ data: JSON.stringify(frame) });
  }
  greet() {
    this.receive({ hello: { version: "test", seq: 1 } });
  }
  close() {
    this.readyState = 3;
    this.onclose?.();
  }
}
const sockets: Socket[] = [];
let engine: Engine;
beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal("window", new EventTarget());
  vi.stubGlobal("document", new EventTarget());
  vi.stubGlobal("navigator", { connection: new EventTarget() });
  vi.stubGlobal("WebSocket", Socket);
  sockets.length = 0;
  engine = new Engine({ url: "https://local.invalid", token: "" });
  engine.open();
});
afterEach(() => {
  engine.close();
  vi.runOnlyPendingTimers();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

it("retires a silent handshake and ignores messages from the old connection", () => {
  const first = sockets[0]!;
  vi.advanceTimersByTime(10000);
  expect(first.readyState).toBe(3);
  expect(engine.status).toMatchObject({ state: "connecting", attempt: 1 });
  engine.retryNow();
  first.greet();
  expect(engine.status.state).toBe("connecting");
  sockets[1]!.greet();
  vi.advanceTimersByTime(11000);
  expect(engine.status.state).toBe("online");
  expect(sockets).toHaveLength(2);
});

it("resumes reads only, reports interrupted actions and never submits a new disconnected action", async () => {
  const first = sockets[0]!;
  first.greet();
  const read = engine.call("workspaces.list", {}, { repeatable: true });
  const write = engine.call("workflows.archive", { id: "example" });
  first.close();
  await expect(write).rejects.toMatchObject({ code: "uncertain" });
  await expect(engine.call("workflows.archive", { id: "other" })).rejects.toMatchObject({
    code: "unavailable",
  });
  window.dispatchEvent(new Event("online"));
  const next = sockets[1]!;
  next.greet();
  expect(next.sent.map((s) => JSON.parse(s).op)).toEqual(["workspaces.list"]);
  next.receive({ id: JSON.parse(next.sent[0]!).id, ok: [] });
  await expect(read).resolves.toEqual([]);
});

it("never resubmits credentials on wake after access is denied", () => {
  sockets[0]!.receive({ error: { code: "auth_required", message: "Device removed" } });
  window.dispatchEvent(new Event("pageshow"));
  document.dispatchEvent(new Event("visibilitychange"));
  vi.advanceTimersByTime(20000);
  expect(engine.status.state).toBe("denied");
  expect(sockets).toHaveLength(1);
});

it("detects a silent connection after sleep and reconnects without stale timers", async () => {
  sockets[0]!.greet();
  window.dispatchEvent(new Event("pageshow"));
  vi.advanceTimersByTime(6000);
  expect(engine.status.state).toBe("connecting");
  window.dispatchEvent(new Event("online"));
  sockets[1]!.greet();
  const check = engine.checkConnection();
  sockets[1]!.receive({ id: JSON.parse(sockets[1]!.sent.at(-1)!).id, ok: true });
  expect(await check).toBeGreaterThan(0);
  vi.advanceTimersByTime(12000);
  expect(engine.status.state).toBe("online");
  expect(sockets).toHaveLength(2);
});

it("negotiates the optional probe and keeps the first event subscription after wake", async () => {
  const first = sockets[0]!;
  first.onopen?.();
  expect(JSON.parse(first.sent.shift()!).protocol).toEqual({ min: 1, max: 2, features: ["probe"] });
  first.receive({
    hello: { version: "test", seq: 7, protocol: { revision: 2, features: ["probe", "future"] } },
  });
  const result = engine.checkConnection();
  expect(JSON.parse(first.sent[0]!)).toMatchObject({ probe: true });
  first.receive({ id: JSON.parse(first.sent[0]!).id, ok: true });
  expect(await result).toBeGreaterThan(0);
  vi.advanceTimersByTime(2);
  expect(JSON.parse(first.sent[1]!)).toMatchObject({ subscribe: { from: 7 } });
  first.close();
  engine.retryNow();
  const older = sockets[1]!;
  older.greet();
  const fallback = engine.checkConnection();
  expect(JSON.parse(older.sent[0]!)).toHaveProperty("subscribe");
  older.receive({ id: JSON.parse(older.sent[0]!).id, ok: true });
  expect(await fallback).toBeGreaterThan(0);
});

it("waits for the requested live channel even when a simultaneous probe returns immediately", async () => {
  const socket = sockets[0]!;
  socket.receive({ hello: { version: "test", seq: 9, protocol: { revision: 2, features: ["probe"] } } });
  const off = engine.onSignal("still-page", () => {});
  const heartbeat = engine.checkConnection();
  const watch = vi.fn();
  const ready = engine.confirmSubscriptions().then((ok) => ok && watch());
  const [probe, feed] = socket.sent.map((raw) => JSON.parse(raw));
  expect(probe.probe).toBe(true);
  expect(feed.subscribe).toEqual({ from: 9, channels: ["still-page"] });
  socket.receive({ id: probe.id, ok: true });
  expect(await heartbeat).toBeGreaterThan(0);
  await vi.advanceTimersByTimeAsync(100);
  expect(watch).not.toHaveBeenCalled();
  expect(socket.sent).toHaveLength(2);
  socket.receive({ id: feed.id, ok: true });
  await ready;
  expect(watch).toHaveBeenCalledOnce();
  off();
});

it("does not start a live watch after the subscribing connection is lost", async () => {
  const socket = sockets[0]!;
  socket.greet();
  const off = engine.onSignal("still-page", () => {});
  const ready = engine.confirmSubscriptions();
  socket.close();
  engine.retryNow();
  sockets[1]!.greet();
  socket.receive({ id: JSON.parse(socket.sent[0]!).id, ok: true });
  expect(await ready).toBe(false);
  off();
});

it.each([
  { hello: { version: "test", seq: 1, protocol: { revision: 3, features: ["probe"] } } },
  { hello: { version: "test", seq: 1, protocol: { revision: 2, features: "probe" } } },
  { error: { code: "conflict", message: "incompatible", data: { reason: "protocol" } } },
])(
  "stops incompatible connections without sending waiting reads or invalidating credentials",
  async (frame) => {
    const read = engine.call("workspaces.list", {}, { repeatable: true });
    const first = sockets[0]!;
    first.receive(frame);
    await expect(read).rejects.toMatchObject({ code: "conflict" });
    expect(first.sent).toHaveLength(0);
    expect(engine.status).toMatchObject({ state: "denied", incompatible: true });
    window.dispatchEvent(new Event("pageshow"));
    vi.advanceTimersByTime(15000);
    expect(sockets).toHaveLength(1);
  },
);

// Simulate another desktop window writing a policy before this one gets
// its storage event. No test ever creates a real network connection.
function desktop() {
  window.__CHAUSAR__ = { url: "http://127.0.0.1:4680", token: "local" };
  let value: string | null = null;
  vi.stubGlobal("localStorage", {
    getItem: () => value,
    setItem: (_key: string, next: string) => {
      value = next;
    },
  });
  return () => {
    value = "on";
  };
}

it("checks the route before the first socket and again before handing over a token", () => {
  const restrict = desktop();
  const first = sockets[0]!;
  restrict();
  first.onopen?.();
  expect(first.sent).toEqual([]);
  expect(first.readyState).toBe(3);
  engine.close();
  engine.open();
  expect(engine.status.state).toBe("denied");
  expect(sockets).toHaveLength(1);
});

it("does not retry a public address after a policy change, including wake and manual retry", async () => {
  const restrict = desktop();
  const first = sockets[0]!;
  first.greet();
  const read = engine.call("workspaces.list", {}, { repeatable: true });
  first.close();
  restrict();
  engine.retryNow();
  await expect(read).rejects.toMatchObject({ message: "Private addresses only" });
  window.dispatchEvent(new Event("pageshow"));
  vi.advanceTimersByTime(30000);
  expect(sockets).toHaveLength(1);
});

it("closes a live public channel on opt-in without replaying a write, leaving private retries authenticated", async () => {
  desktop();
  const first = sockets[0]!;
  first.greet();
  const write = engine.call("workflows.archive", { id: "example" });
  setPrivateOnly(true);
  await expect(write).rejects.toMatchObject({ code: "uncertain" });
  expect(first.readyState).toBe(3);
  engine.close();
  engine = new Engine({ url: "https://10.1.2.3:8443", token: "example" });
  engine.open();
  sockets[1]!.close();
  vi.advanceTimersByTime(1000);
  expect(sockets.map((s) => s.url)).toEqual([
    "wss://local.invalid/rpc",
    "wss://10.1.2.3:8443/rpc",
    "wss://10.1.2.3:8443/rpc",
  ]);
  const next = sockets[2]!;
  next.onopen?.();
  expect(JSON.parse(next.sent[0]!)).toMatchObject({ token: "example", protocol: { min: 1, max: 2 } });
  expect(engine.status.state).toBe("connecting");
  next.greet();
  expect(engine.status.state).toBe("online");
});

it("ends live access on a role change even if the close frame is lost", async () => {
  const socket = sockets[0]!;
  socket.greet();
  const write = engine.call("devices.pair_cancel", { id: "old" });
  const read = engine.call("people.me", {}, { repeatable: true });
  const event = vi.fn();
  engine.onEvent(event);
  socket.receive({ error: { code: "auth_required", message: "Access changed" } });
  expect(engine.status.state).toBe("connecting");
  await expect(write).rejects.toMatchObject({ code: "uncertain" });
  engine.retryNow();
  const next = sockets[1]!;
  const id = JSON.parse(socket.sent[1]!).id;
  socket.receive({ id, ok: { role: "owner" } });
  next.receive({ id, ok: { role: "owner" } });
  next.receive({ event: { seq: 90 } });
  next.greet();
  expect(next.sent.map((raw) => JSON.parse(raw).op)).toEqual(["people.me"]);
  next.receive({ id, ok: { role: "viewer" } });
  await expect(read).resolves.toEqual({ role: "viewer" });
  expect(event).not.toHaveBeenCalled();
  vi.advanceTimersByTime(1);
  expect(JSON.parse(next.sent[1]!).subscribe.from).toEqual(1);
});

it("settles a sent change on an immediate remount and resumes only the read", async () => {
  sockets[0]!.greet();
  const action = engine.call("devices.revoke", { id: "old" });
  const read = engine.call("devices.list", {}, { repeatable: true });
  engine.close();
  engine.open();
  await expect(action).rejects.toMatchObject({ code: "uncertain" });
  const next = sockets[1]!;
  next.greet();
  expect(next.sent.map((raw) => JSON.parse(raw).op)).toEqual(["devices.list"]);
  next.receive({ id: JSON.parse(next.sent[0]!).id, ok: [] });
  await expect(read).resolves.toEqual([]);
});

it("never sends a pending read after a broken greeting or a refused login", async () => {
  const read = engine.call("workspaces.list", {}, { repeatable: true });
  sockets[0]!.onmessage?.({ data: "{" });
  engine.retryNow();
  sockets[1]!.receive({ error: { code: "auth_required", message: "Removed" } });
  await expect(read).rejects.toMatchObject({ code: "auth_required" });
  vi.advanceTimersByTime(30000);
  expect(sockets).toHaveLength(2);
  expect(sockets.flatMap((s) => s.sent)).toEqual([]);
});

it("pauses a silent desktop startup after six retries and needs a fresh click each time", () => {
  desktop();
  vi.advanceTimersByTime(200_000);
  expect(sockets).toHaveLength(7);
  expect(engine.status).toEqual({ state: "connecting", since: null, attempt: 6, paused: true });
  for (const type of ["online", "pageshow", "offline"]) window.dispatchEvent(new Event(type));
  document.dispatchEvent(new Event("visibilitychange"));
  (navigator as Navigator & { connection?: EventTarget }).connection?.dispatchEvent(new Event("change"));
  vi.advanceTimersByTime(200_000);
  expect(sockets).toHaveLength(7);
  engine.retryNow();
  vi.advanceTimersByTime(200_000);
  expect(sockets).toHaveLength(8);
  expect(engine.status).toMatchObject({ paused: true });
  engine.retryNow();
  sockets.at(-1)!.greet();
  vi.advanceTimersByTime(31_000);
  sockets.at(-1)!.close();
  expect(engine.status).toMatchObject({ state: "connecting", attempt: 1 });
  vi.advanceTimersByTime(500);
  expect(sockets).toHaveLength(10);
  expect(new Set(sockets.map((s) => s.url))).toEqual(new Set(["wss://local.invalid/rpc"]));
});

it("bounds reconnect even if every desktop handshake succeeds but workspace reads hang", async () => {
  desktop();
  const read = engine.call("workspaces.list", {}, { repeatable: true });
  sockets[0]!.greet();
  const action = engine.call("workflows.archive", { id: "example" });
  vi.advanceTimersByTime(10_000);
  await expect(action).rejects.toMatchObject({ code: "uncertain" });
  for (let i = 1; i <= 6; i++) {
    vi.advanceTimersToNextTimer();
    sockets[i]!.greet();
    vi.advanceTimersByTime(10_000);
  }
  vi.advanceTimersByTime(120_000);
  expect(sockets).toHaveLength(7);
  expect(engine.status).toMatchObject({ state: "connecting", paused: true });
  await expect(engine.call("workflows.archive", { id: "second" })).rejects.toMatchObject({
    code: "unavailable",
  });
  engine.retryNow();
  const last = sockets.at(-1)!;
  last.greet();
  const id = JSON.parse(last.sent[0]!).id;
  last.receive({ id, ok: [] });
  await expect(read).resolves.toEqual([]);
  vi.advanceTimersByTime(30_000);
  expect(engine.status.state).toBe("online");
  expect(sockets.flatMap((s) => s.sent).filter((m) => m.includes("workflows.archive"))).toHaveLength(1);
});

it("checks the exact saved login again before reconnect, credential handoff and replay", async () => {
  for (const phase of ["retry", "open", "hello"]) {
    engine.close();
    let valid = true;
    engine = new Engine({ url: "https://local.invalid", token: "fixture" }, () => valid);
    engine.open();
    const read = engine.call("people.me", {}, { repeatable: true });
    sockets.at(-1)!.close();
    if (phase === "retry") valid = false;
    engine.retryNow();
    const socket = sockets.at(-1)!;
    if (phase === "open") valid = false;
    socket.onopen?.();
    valid = false;
    socket.greet();
    await expect(read).rejects.toMatchObject({ code: "auth_required" });
    expect(socket.sent).toHaveLength(phase === "hello" ? 1 : 0);
    expect(engine.status.state).toBe("denied");
  }
});
