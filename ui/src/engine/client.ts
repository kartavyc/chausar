/**
 * One WebSocket per engine, as described in docs/protocol.md. Calls, cancellation, durable events
 * replayed from the last one seen, and live signals. Nothing here knows about React.
 */
import type { Error as EngineErrorShape, Event } from "@/contracts";
import { canConnect, onNetworkChange } from "./network";
import { t } from "@/i18n";
import type { Input, OpName, Output } from "./ops";

export type Link = { url: string; token: string };
export type Status =
  /** First connection, or coming back after a drop. `since` is when we last had the engine. */
  | { state: "connecting"; since: number | null; attempt: number; nextAt?: number; paused?: boolean }
  | { state: "online"; version: string }
  /** The engine refused this login or could not agree on a wire version. */
  | { state: "denied"; message: string; incompatible?: boolean };
export type Signal = { workspace_id?: string; channel: string; kind: string; data: unknown };
export type CallOptions = {
  workspace?: string | null;
  signal?: AbortSignal;
  /** Safe to send again after a dropped connection. Reads are; actions are not. */
  repeatable?: boolean;
};

export class EngineError extends Error implements EngineErrorShape {
  code: EngineErrorShape["code"];
  recovery?: string | null;
  data?: unknown;
  constructor(e: {
    code: EngineErrorShape["code"];
    message: string;
    recovery?: string | null;
    data?: unknown;
  }) {
    super(e.message);
    this.name = "EngineError";
    this.code = e.code;
    this.recovery = e.recovery ?? null;
    this.data = e.data ?? null;
  }
  /** A named part of `data`, such as `connector` or `approval_id`. */
  get(key: string): string | undefined {
    const d = this.data as Record<string, unknown> | null;
    const v = d && typeof d === "object" ? d[key] : undefined;
    return typeof v === "string" ? v : undefined;
  }
}

const offer = { min: 1, max: 2, features: ["probe"] };
type Welcome = {
  version: string;
  seq: number;
  protocol?: { revision: number; features: string[] };
};

type Frame = {
  id?: number;
  ok?: unknown;
  error?: ConstructorParameters<typeof EngineError>[0];
  hello?: Welcome;
  event?: Event;
  signal?: Signal;
};
type Pending = {
  frame: string;
  repeatable: boolean;
  startup?: boolean;
  sent: boolean;
  resolve(v: unknown): void;
  reject(e: unknown): void;
};

const PING_TIMEOUT = 6_000;
const MAX_WAIT = 15_000;
const DESKTOP_RETRIES = 6;
const STABLE_AFTER = 30_000;
const HELLO_TIMEOUT = 10_000;

// Safari lacks the connection API. The regular browser lifecycle events still work there.
const network = () => (navigator as Navigator & { connection?: EventTarget }).connection;

export class Engine {
  private socket: WebSocket | null = null;
  private nextId = 1;
  private pending = new Map<number, Pending>();
  private lastSeq: number | null = null;
  private lastSeen: number | null = null;
  private attempt = 0;
  private connectedAt = 0;
  private retry: ReturnType<typeof setTimeout> | undefined;
  private handshake: ReturnType<typeof setTimeout> | undefined;
  private resubscribe: ReturnType<typeof setTimeout> | undefined;
  private closed = true;
  private stopWatching?: () => void;
  private probe = false;
  private listeners = new Set<() => void>();
  private eventListeners = new Set<(e: Event) => void>();
  private resetListeners = new Set<() => void>();
  private channels = new Map<string, Set<(s: Signal) => void>>();
  status: Status = { state: "connecting", since: null, attempt: 0 };

  constructor(
    readonly link: Link,
    private readonly stillSaved?: () => boolean,
  ) {}

  open() {
    if (!this.closed) return;
    this.closed = false;
    this.stopWatching = onNetworkChange(() => this.allowed());
    window.addEventListener("online", this.nudge);
    window.addEventListener("offline", this.nudge);
    window.addEventListener("pageshow", this.nudge);
    network()?.addEventListener("change", this.nudge);
    document.addEventListener("visibilitychange", this.nudge);
    this.connect();
  }
  close() {
    this.closed = true;
    this.stopWatching?.();
    clearTimeout(this.retry);
    clearTimeout(this.resubscribe);
    clearTimeout(this.handshake);
    window.removeEventListener("online", this.nudge);
    window.removeEventListener("offline", this.nudge);
    window.removeEventListener("pageshow", this.nudge);
    network()?.removeEventListener("change", this.nudge);
    document.removeEventListener("visibilitychange", this.nudge);
    const ws = this.socket;
    // A remount can reopen the engine before the deferred cleanup. Settle
    // already-sent actions now and let reads wait for the new handshake.
    this.dropped(false);
    ws?.close();
    this.status = { state: "connecting", since: null, attempt: 0 };
    // React may close and reopen in the same breath; calls only fail if it stays closed.
    setTimeout(() => {
      if (!this.closed) return;
      for (const p of this.pending.values()) p.reject(cancelled());
      this.pending.clear();
    });
  }
  /** Try now instead of waiting for the next attempt. */
  retryNow = () => {
    if (this.closed || this.status.state !== "connecting") return;
    clearTimeout(this.retry);
    this.connect();
  };

  // --- calls -----------------------------------------------------------------------------------

  call<N extends OpName>(op: N, input: Input<N>, opts: CallOptions = {}): Promise<Output<N>> {
    const id = this.nextId++;
    const frame = JSON.stringify({ id, op, input, workspace: opts.workspace ?? undefined });
    return new Promise<Output<N>>((resolve, reject) => {
      if (opts.signal?.aborted) return reject(cancelled());
      // A disconnected click must never turn into a delayed approval, payment or send.
      // Reads can wait for the next authenticated connection. An action needs a fresh click.
      if (this.status.state === "online" && this.socket?.readyState !== WebSocket.OPEN) this.dropped();
      if (this.status.state === "connecting" && !opts.repeatable) {
        return reject(
          new EngineError({
            code: "unavailable",
            message: t("No connection. This action was not sent."),
            recovery: t("Try again once Chausar reconnects."),
          }),
        );
      }
      const p: Pending = {
        frame,
        repeatable: opts.repeatable ?? false,
        startup: opts.repeatable && ["system.operations", "workspaces.list", "people.me"].includes(op),
        sent: false,
        resolve: resolve as (v: unknown) => void,
        reject,
      };
      this.pending.set(id, p);
      opts.signal?.addEventListener(
        "abort",
        () => {
          if (!this.pending.delete(id)) return;
          if (p.sent) this.send(JSON.stringify({ cancel: id }));
          reject(cancelled());
        },
        { once: true },
      );
      if (this.status.state === "online") {
        this.submit(id, p);
      } else if (this.status.state === "denied") {
        this.pending.delete(id);
        reject(
          new EngineError({
            code: this.status.incompatible ? "conflict" : "auth_required",
            message: this.status.message,
          }),
        );
      }
    });
  }

  // --- subscriptions ---------------------------------------------------------------------------

  /** Connection status, shaped for `useSyncExternalStore`. */
  onStatus = (f: () => void) => {
    this.listeners.add(f);
    return () => void this.listeners.delete(f);
  };
  getStatus = () => this.status;
  /** Every durable event, in order, once. */
  onEvent(f: (e: Event) => void) {
    this.eventListeners.add(f);
    return () => void this.eventListeners.delete(f);
  }
  /** The engine behind this address changed, so nothing cached can be trusted. */
  onReset(f: () => void) {
    this.resetListeners.add(f);
    return () => void this.resetListeners.delete(f);
  }
  onSignal(channel: string, f: (s: Signal) => void) {
    const set = this.channels.get(channel) ?? new Set();
    if (set.size === 0) {
      this.channels.set(channel, set);
      this.follow();
    }
    set.add(f);
    return () => {
      set.delete(f);
      if (set.size === 0 && this.channels.get(channel) === set) {
        this.channels.delete(channel);
        this.follow();
      }
    };
  }

  // --- connection ------------------------------------------------------------------------------

  // A saved login may be open in another window or in the computer chooser.
  // Stop it in place. Never retry it through another address.
  private allowed() {
    if (canConnect(this.link.url)) return true;
    if (!this.closed && this.status.state !== "denied") {
      if (this.status.state === "online") {
        // Keep the usual uncertain result for changes already sent.
        const ws = this.socket;
        this.dropped(false);
        ws?.close();
      }
      clearTimeout(this.retry);
      this.refused(t("Private addresses only"));
    }
    return false;
  }

  // A removal or replacement in a second window can beat its storage event.
  private loginValid() {
    if (!this.stillSaved || this.stillSaved()) return true;
    this.refused(t("This device no longer has access. Check the invitation on that computer."));
    return false;
  }

  private connect() {
    if (this.closed || this.status.state !== "connecting") return;
    clearTimeout(this.handshake);
    const old = this.socket;
    this.socket = null;
    old?.close();
    this.setStatus({ state: "connecting", since: this.lastSeen, attempt: this.attempt });
    if (!this.allowed() || !this.loginValid()) return;
    let ws: WebSocket;
    try {
      ws = new WebSocket(this.link.url.replace(/^http/, "ws").replace(/\/$/, "") + "/rpc");
    } catch {
      this.dropped();
      return;
    }
    this.socket = ws;
    // Some networks accept a socket without returning the authenticated hello.
    this.handshake = setTimeout(() => this.expire(ws), HELLO_TIMEOUT);
    ws.onopen = () => {
      if (this.socket === ws && this.allowed() && this.loginValid())
        ws.send(JSON.stringify({ token: this.link.token, protocol: offer }));
    };
    ws.onmessage = (m) => {
      if (this.socket !== ws) return;
      let frame: Frame;
      try {
        frame = JSON.parse(m.data as string) as Frame;
      } catch {
        this.expire(ws);
        return;
      }
      if (!frame || typeof frame !== "object") return this.expire(ws);
      this.receive(frame);
    };
    ws.onclose = () => {
      if (this.socket === ws) this.dropped();
    };
  }

  private expire(ws: WebSocket) {
    if (this.socket !== ws) return;
    this.dropped();
    ws.close();
  }

  private dropped(retry = true) {
    clearTimeout(this.handshake);
    clearTimeout(this.resubscribe);
    this.socket = null;
    if (this.status.state === "online") {
      this.lastSeen = Date.now();
      // A server that accepts hello and immediately drops the socket is
      // still the same outage. Only a sustained connection earns a new budget.
      if (this.lastSeen - this.connectedAt >= STABLE_AFTER) this.attempt = 0;
    }
    for (const [id, p] of this.pending) {
      if (!p.sent) continue;
      if (p.repeatable) {
        p.sent = false;
      } else {
        this.pending.delete(id);
        p.reject(
          new EngineError({
            code: "uncertain",
            message: "The connection dropped before Chausar answered.",
            recovery: "Check whether it happened before trying again.",
          }),
        );
      }
    }
    if (!retry || this.closed || this.status.state === "denied") return;
    if (window.__CHAUSAR__ && this.attempt >= DESKTOP_RETRIES) {
      this.setStatus({ state: "connecting", since: this.lastSeen, attempt: this.attempt, paused: true });
      return;
    }
    const wait = Math.min(MAX_WAIT, 250 * 2 ** Math.min(this.attempt, 6)) * (0.75 + Math.random() / 2);
    this.attempt++;
    this.setStatus({
      state: "connecting",
      since: this.lastSeen,
      attempt: this.attempt,
      nextAt: Date.now() + wait,
    });
    this.retry = setTimeout(() => this.connect(), wait);
  }

  private receive(f: Frame) {
    if (this.status.state !== "online") {
      // No replies, signals or replay cursors belong to this connection yet.
      if (f.error) {
        const error = new EngineError(f.error);
        this.refused(error.message, error.code === "conflict" && error.get("reason") === "protocol");
      } else if (f.hello) this.welcome(f.hello);
      return;
    }
    if (f.event) {
      if (this.lastSeq !== null && f.event.seq <= this.lastSeq) return;
      this.lastSeq = f.event.seq;
      for (const l of this.eventListeners) l(f.event);
    } else if (f.signal) {
      for (const l of this.channels.get(f.signal.channel) ?? []) l(f.signal);
      for (const l of this.channels.get("*") ?? []) l(f.signal);
    } else if (f.id !== undefined) {
      const p = this.pending.get(f.id);
      if (!p) return;
      this.pending.delete(f.id);
      if (f.error) p.reject(new EngineError(f.error));
      else p.resolve(f.ok);
    } else if (f.error?.code === "auth_required" && this.socket) {
      // The host ends a live session for both a role edit and a revocation.
      // Drop cached access immediately. Only a new handshake can tell which.
      this.expire(this.socket);
    }
  }

  private refused(message: string, incompatible = false) {
    clearTimeout(this.handshake);
    const ws = this.socket;
    this.socket = null;
    ws?.close();
    if (incompatible) message = t("These versions of Chausar cannot connect. Update the app and server.");
    this.setStatus({ state: "denied", message, incompatible });
    for (const p of this.pending.values())
      p.reject(new EngineError({ code: incompatible ? "conflict" : "auth_required", message }));
    this.pending.clear();
  }

  private welcome(hello: Welcome) {
    if (this.status.state !== "connecting") return;
    // A host that predates negotiation ignores the offer. New hosts must
    // explicitly select an offered revision before any pending read is sent.
    if (typeof hello.version !== "string" || !Number.isSafeInteger(hello.seq) || hello.seq < 0) {
      this.refused("", true);
      return;
    }
    const choice = hello.protocol;
    if (
      choice !== undefined &&
      (!choice ||
        !Number.isInteger(choice.revision) ||
        choice.revision < offer.min ||
        choice.revision > offer.max ||
        !Array.isArray(choice.features) ||
        !choice.features.every((f) => typeof f === "string"))
    ) {
      this.refused("", true);
      return;
    }
    if (!this.loginValid()) return;
    this.probe = choice?.revision === 2 && choice.features.includes("probe");
    clearTimeout(this.handshake);
    // A lower sequence means a different or restored database at the same address.
    if (this.lastSeq !== null && hello.seq < this.lastSeq) {
      this.lastSeq = hello.seq;
      for (const l of this.resetListeners) l();
    }
    this.lastSeq ??= hello.seq;
    this.connectedAt = Date.now();
    if (!window.__CHAUSAR__) this.attempt = 0;
    this.setStatus({ state: "online", version: hello.version });
    this.follow(0);
    for (const [id, p] of this.pending) {
      if (!p.sent) this.submit(id, p);
    }
  }

  private submit(id: number, p: Pending) {
    const ws = this.socket;
    this.send(p.frame);
    p.sent = true;
    // A hello alone cannot open the desk if the server never answers its
    // first reads. Only retire the socket that actually sent this read.
    if (window.__CHAUSAR__ && ws && p.startup) {
      setTimeout(() => {
        if (this.pending.get(id) === p) this.expire(ws);
      }, HELLO_TIMEOUT);
    }
  }

  private follow(wait = 10) {
    clearTimeout(this.resubscribe);
    this.resubscribe = setTimeout(() => void this.subscribeNow().catch(() => {}), wait);
  }
  /** Older peers acknowledge a subscription in place of a separate connection check. */
  private subscribeNow(checkOnly = false): Promise<unknown> {
    if (this.status.state !== "online" || !this.allowed()) return Promise.resolve();
    const id = this.nextId++;
    const frame = JSON.stringify(
      checkOnly
        ? { id, probe: true }
        : {
            id,
            subscribe: { from: this.lastSeq, channels: [...this.channels.keys()] },
          },
    );
    this.send(frame);
    return new Promise((resolve, reject) =>
      this.pending.set(id, { frame, repeatable: false, sent: true, resolve, reject }),
    );
  }
  /** After sleep or a network change the socket can look open and be dead. Ask, and reconnect if silent. */
  private nudge = () => {
    if (this.closed || document.visibilityState === "hidden") return;
    if (this.status.state !== "online") {
      if (this.status.state === "connecting" && !this.status.paused && !this.socket) this.retryNow();
      return;
    }
    void this.checkConnection();
  };

  /** Check the actual authenticated channel. A browser's online flag cannot tell us whether
   * a private server is reachable, and losing Wi-Fi need not affect a local engine. */
  checkConnection(): Promise<number | null> {
    return this.roundTrip(this.probe);
  }

  /** Flush the current channel list. A probe reply alone cannot guarantee delivery of a first frame. */
  async confirmSubscriptions(): Promise<boolean> {
    return (await this.roundTrip(false)) !== null;
  }

  private async roundTrip(checkOnly: boolean): Promise<number | null> {
    const ws = this.socket;
    if (!ws || this.status.state !== "online") return null;
    // A dedicated probe must leave any pending change to the live feed intact.
    if (!checkOnly) clearTimeout(this.resubscribe);
    const start = performance.now();
    const dead = setTimeout(() => this.expire(ws), PING_TIMEOUT);
    try {
      await this.subscribeNow(checkOnly);
      return ws === this.socket ? Math.max(1, Math.round(performance.now() - start)) : null;
    } catch {
      return null;
    } finally {
      clearTimeout(dead);
    }
  }

  private send(frame: string) {
    if (this.socket?.readyState === WebSocket.OPEN && this.allowed()) this.socket.send(frame);
  }
  private setStatus(s: Status) {
    this.status = s;
    for (const l of this.listeners) l();
  }
}

function cancelled() {
  return new EngineError({ code: "cancelled", message: "Stopped." });
}
/** Anything thrown, as something a person can read. */
export function asError(e: unknown): EngineError {
  if (e instanceof EngineError) return e;
  return new EngineError({ code: "internal", message: "Something went wrong.", data: { detail: String(e) } });
}
