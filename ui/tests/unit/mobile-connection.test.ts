import { beforeEach, afterEach, it, expect, vi } from "vitest";
import { Engine } from "@/engine/client";

// An in-process transport with a controllable handshake and delivery. No real servers.
class Socket {
  static OPEN = 1;
  readyState = 1;
  onmessage?: (m: { data: string }) => void;
  onclose?: () => void;
  sent: string[] = [];
  constructor() {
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
