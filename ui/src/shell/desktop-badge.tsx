import { useLayoutEffect } from "react";
import type { ConversationHistoryCursor } from "@/contracts";
import { type Engine, useCurrentServer, useEngine, useHas } from "@/engine";
import { onNetworkChange } from "@/engine/network";
import { currentServer, servers, windowComputer } from "@/engine/servers";

type Invoke = (command: string, payload: Record<string, unknown>) => Promise<unknown>;
type Desktop = NonNullable<Window["__TAURI__"]> & {
  core?: { invoke: Invoke };
  window?: { getCurrentWindow?: () => { label: string } };
};
type Scope = { server: string; reader: string };
type Snapshot = { unread: number; local_owner: boolean };
const PAGE = 200;
const MAX = 9999;
const UPDATE = new Set(["conversations", "messages", "runs"]);
const ACCESS = new Set(["agents", "devices", "people", "privacy", "workspaces"]);

function isUnread(row: { unread: number }) {
  return Number.isSafeInteger(row.unread) && row.unread > 0;
}

export async function readBadge(
  engine: Pick<Engine, "call">,
  signal: AbortSignal,
  { local, direct }: { local: boolean; direct: boolean },
): Promise<Snapshot | null> {
  signal.throwIfAborted();
  const [me, workspaces] = await Promise.all([
    engine.call("people.me", {}, { signal }),
    engine.call("workspaces.list", {}, { signal }),
  ]);
  if (me.host_owner !== true && !me.device_id) return null;
  const may = (op: string) => !me.may || me.may.includes(op);
  let unread = 0;
  for (const workspace of workspaces) {
    if (workspace.state !== "active" || (me.workspaces && !me.workspaces.includes(workspace.id))) continue;
    const options = { workspace: workspace.id, signal };
    if (may("conversations.list")) {
      const counted = new Set<string>();
      const cursors = new Set<string>();
      let before: ConversationHistoryCursor | undefined;
      for (;;) {
        signal.throwIfAborted();
        const rows = await engine.call("conversations.list", { limit: PAGE, history: { before } }, options);
        for (const row of rows) {
          if (
            row.workspace_id === workspace.id &&
            row.state !== "archived" &&
            row.channel_state !== "archived" &&
            row.agent_access !== "none" &&
            isUnread(row) &&
            !counted.has(row.id)
          ) {
            counted.add(row.id);
            unread++;
          }
        }
        const last = rows.at(-1);
        if (rows.length < PAGE || !last || unread >= MAX) break;
        // A server that ignores the history cursor cannot confirm a complete count.
        if (last.workspace_id !== workspace.id || cursors.has(last.id)) return null;
        cursors.add(last.id);
        before = { id: last.id, pinned: last.pinned, last_at: last.last_at };
      }
    }
    if (unread >= MAX) break;
    if (
      direct &&
      workspace.kind === "business" &&
      (me.host_owner === true || me.role === "member") &&
      may("direct.people") &&
      may("direct.send")
    ) {
      signal.throwIfAborted();
      const { peers } = await engine.call("direct.people", {}, options);
      unread += new Set(peers.filter(isUnread).map((peer) => peer.key)).size;
    }
    if (unread >= MAX) break;
  }
  signal.throwIfAborted();
  return { unread: Math.min(unread, MAX), local_owner: local && me.host_owner === true };
}

async function fingerprint(parts: string[]) {
  const hash = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(JSON.stringify(parts)));
  return Array.from(new Uint8Array(hash), (byte) => byte.toString(16).padStart(2, "0")).join("");
}

export async function badgeScope(url: string, token: string): Promise<Scope> {
  const origin = new URL(url).origin;
  const [server, reader] = await Promise.all([
    fingerprint(["desktop-badge-server", origin]),
    fingerprint(["desktop-badge-reader", origin, token]),
  ]);
  return { server, reader };
}

// Read start time orders overlapping samples from different windows of the same server.
const stamp = () => Math.trunc((performance.timeOrigin + performance.now()) * 1000);

export function badgeReporter(
  invoke: Invoke,
  scope: () => Promise<Scope>,
  read: (signal: AbortSignal) => Promise<Snapshot | null>,
  active: () => boolean,
) {
  type Session = { abort: AbortController; number?: number; busy: boolean; again: boolean };
  let session: Session | undefined;
  const end = (number: number, invalidate = false) =>
    void invoke("end_badge", { number, invalidatedAt: invalidate ? stamp() : null }).catch(() => {});
  const clear = (invalidate = false) => {
    const old = session;
    session = undefined;
    old?.abort.abort();
    if (old?.number !== undefined) end(old.number, invalidate);
  };
  const refresh = async () => {
    if (!active()) return clear();
    const current = (session ??= { abort: new AbortController(), busy: false, again: false });
    const live = () => session === current && active();
    if (current.busy) {
      current.again = true;
      return;
    }
    current.busy = true;
    current.again = false;
    try {
      if (current.number === undefined) {
        const keys = await scope();
        if (!live()) return;
        const value = await invoke("begin_badge", { ...keys, started: stamp() });
        if (typeof value !== "number" || !Number.isSafeInteger(value) || value < 1) return;
        if (!live()) return end(value);
        current.number = value;
      }
      const started = stamp();
      const signal = AbortSignal.any([current.abort.signal, AbortSignal.timeout(10_000)]);
      const snapshot = await read(signal).catch(() => null);
      if (!live()) return;
      const accepted = await invoke("report_badge", { number: current.number, started, snapshot });
      if (accepted === false && live()) {
        // A main window can be hidden and reopened during the same page session.
        clear();
        void refresh();
      }
    } catch {
      if (live()) clear();
    } finally {
      current.busy = false;
      if (current.again && live()) void refresh();
    }
  };
  return { refresh, clear };
}

export function DesktopBadge() {
  const desktop = window.__TAURI__ as Desktop | undefined;
  const invoke = desktop?.core?.invoke;
  const label = desktop?.window?.getCurrentWindow?.().label;
  if (!invoke || !label || !/^main(?:-\d+)?$/.test(label)) return null;
  return <ReportBadge invoke={invoke} />;
}

function ReportBadge({ invoke }: { invoke: Invoke }) {
  const engine = useEngine();
  const { url, token } = useCurrentServer();
  const direct = useHas("direct.people");
  useLayoutEffect(() => {
    let pageOpen = true;
    let keys: Promise<Scope> | undefined;
    const active = () => {
      const selected = currentServer(servers.get());
      return (
        pageOpen && engine.status.state === "online" && selected?.url === url && selected.token === token
      );
    };
    const host = window.__CHAUSAR__;
    const local = host?.url === url && host.token === token;
    const reporter = badgeReporter(
      invoke,
      () => (keys ??= badgeScope(url, token)),
      (signal) => readBadge(engine, signal, { local, direct }),
      active,
    );
    const refresh = () => void reporter.refresh();
    const recheckAccess = () => {
      reporter.clear(true);
      refresh();
    };
    const selectionChanged = () => {
      if (!active()) {
        const stillSaved = servers
          .get()
          .servers.some((server) => server.url === url && server.token === token);
        reporter.clear(!stillSaved);
      }
    };
    const leavePage = () => {
      pageOpen = false;
      reporter.clear();
    };
    const resumePage = () => {
      pageOpen = true;
      refresh();
    };
    const off = [
      servers.subscribe(selectionChanged),
      windowComputer.subscribe(selectionChanged),
      onNetworkChange(() => {
        if (active()) refresh();
        else reporter.clear(true);
      }),
      engine.onStatus(() => {
        if (active()) refresh();
        else reporter.clear(true);
      }),
      engine.onReset(recheckAccess),
      engine.onEvent(({ topic }) => {
        if (ACCESS.has(topic)) recheckAccess();
        else if (UPDATE.has(topic)) refresh();
      }),
    ];
    window.addEventListener("focus", refresh);
    window.addEventListener("pagehide", leavePage);
    window.addEventListener("pageshow", resumePage);
    // Read cursors and direct messages are private and may have no durable event.
    const timer = setInterval(refresh, 15_000);
    refresh();
    return () => {
      leavePage();
      clearInterval(timer);
      window.removeEventListener("focus", refresh);
      window.removeEventListener("pagehide", leavePage);
      window.removeEventListener("pageshow", resumePage);
      off.forEach((unsubscribe) => unsubscribe());
    };
  }, [engine, url, token, direct, invoke]);
  return null;
}
