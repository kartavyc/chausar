import { useLayoutEffect } from "react";
import type { Health } from "@/contracts";
import { Engine, useEngine, useStatus } from "@/engine";
import { canConnect } from "@/engine/network";
import { type Server, currentServer, loginStillSaved, servers } from "@/engine/servers";
import { isMac } from "@/kit/format";
import { useLocalMacOwner } from "@/shell/desktop-menu";
import { filterKey, useStripComputers } from "./activity-computers";
import { type Totals, useStripPreference } from "./activity-preference";

const count = (n: unknown): n is number =>
  typeof n === "number" && Number.isSafeInteger(n) && n >= 0 && n <= 0xffffffff;

// Match the supervisor's definition of waiting. Missing job states are zero,
// but a missing queue, bad database or invalid figure makes the sample unknown.
export function activityCounts(health: Health) {
  const jobs = health?.jobs;
  if (health?.database !== "ok" || !jobs || typeof jobs !== "object" || Array.isArray(jobs)) return;
  const { running = 0, waiting = 0, queued = 0 } = jobs;
  const approvals = health.pending_approvals;
  if (![running, waiting, queued, approvals].every(count) || !count(waiting + queued)) return;
  return { running, waiting: waiting + queued, approvals };
}

export async function readActivity(engine: Pick<Engine, "call">, signal: AbortSignal) {
  const me = await engine.call("people.me", {}, { signal });
  if (me.role !== "owner" || me.workspaces != null || (me.may != null && !me.may.includes("system.health")))
    return;
  signal.throwIfAborted();
  return activityCounts(await engine.call("system.health", {}, { signal }));
}

export function combineActivity(samples: ReturnType<typeof activityCounts>[], all: boolean): Totals | null {
  const totals = { online: 0, unavailable: 0, running: 0, waiting: 0, approvals: 0 };
  for (const sample of samples) {
    if (!sample) {
      totals.unavailable++;
      continue;
    }
    totals.online++;
    totals.running += sample.running;
    totals.waiting += sample.waiting;
    totals.approvals += sample.approvals;
  }
  if ((!all && totals.online !== 1) || !Object.values(totals).every(count)) return null;
  return totals;
}

// The main window is the only publisher, even when preferences are being
// edited elsewhere. Never let a late poll overtake a disconnect or removal.
let last = 0;
const stamp = () => (last = Math.max(last + 1, Date.now() * 1000));

function watchActivity(
  chosen: Server[],
  all: boolean,
  active: () => boolean,
  publish: (started: number, totals: Totals | null) => void,
) {
  let pageOpen = true;
  let pass: AbortController | undefined;
  const peers = chosen.map((server) => {
    const allowed = () => active() && canConnect(server.url) && loginStillSaved(server);
    return { allowed, engine: new Engine(server, allowed) };
  });
  const clear = () => {
    pass?.abort();
    publish(stamp(), null);
  };
  const refresh = async () => {
    pass?.abort();
    const current = (pass = new AbortController());
    if (!pageOpen || !active()) return clear();
    const started = stamp();
    const signal = AbortSignal.any([current.signal, AbortSignal.timeout(4000)]);
    const samples = await Promise.all(
      peers.map(async ({ engine, allowed }) => {
        if (!allowed() || engine.status.state !== "online") return;
        return readActivity(engine, signal).catch(() => undefined);
      }),
    );
    if (current.signal.aborted) return;
    if (!active() || !peers.every((p) => p.allowed())) return clear();
    publish(started, combineActivity(samples, all));
  };
  let pending: ReturnType<typeof setTimeout> | undefined;
  const changed = () => {
    clear();
    clearTimeout(pending);
    pending = setTimeout(() => void refresh(), 100);
  };
  const off = peers.flatMap(({ engine }) => [
    engine.onStatus(changed),
    engine.onReset(changed),
    engine.onEvent(({ topic }) => {
      if (topic === "devices" || topic === "workspaces") changed();
    }),
  ]);
  peers.forEach(({ engine }) => engine.open());
  if (!peers.length) void refresh();
  const timer = setInterval(() => void refresh(), 8000);
  const leave = () => {
    pageOpen = false;
    clearTimeout(pending);
    clear();
  };
  const resume = () => {
    pageOpen = true;
    changed();
  };
  window.addEventListener("pagehide", leave);
  window.addEventListener("pageshow", resume);
  return () => {
    clearInterval(timer);
    window.removeEventListener("pagehide", leave);
    window.removeEventListener("pageshow", resume);
    off.forEach((stop) => stop());
    leave();
    peers.forEach(({ engine }) => engine.close());
  };
}

export function ActivityStripReporter() {
  const shell = window.__TAURI__ as { webview?: { getCurrentWebview(): { label: string } } } | undefined;
  const local = useLocalMacOwner();
  const online = useStatus().state === "online";
  if (!local || !online || !isMac || shell?.webview?.getCurrentWebview().label !== "main") return null;
  return <OwnerStrip />;
}

function OwnerStrip() {
  const { preference, invoke, server, hindi } = useStripPreference(true);
  const selection = preference?.enabled && preference.filter && filterKey(preference.filter);
  const revision = preference?.revision;
  if (!selection || selection === "local" || revision === undefined || !invoke || !server) return null;
  return <Report selection={selection} revision={revision} server={server} hindi={hindi} invoke={invoke} />;
}

function Report({
  selection,
  revision,
  server,
  hindi,
  invoke,
}: {
  selection: string;
  revision: number;
  server: string;
  hindi: boolean;
  invoke: NonNullable<ReturnType<typeof useStripPreference>["invoke"]>;
}) {
  const host = useEngine();
  const computers = useStripComputers();
  useLayoutEffect(() => {
    if (!computers) return;
    const all = selection === "all";
    const chosen = computers.filter((c) => all || filterKey(c.key) === selection).map((c) => c.server);
    const active = () => {
      const here = currentServer(servers.get());
      return host.status.state === "online" && here?.url === server && here.token === host.link.token;
    };
    return watchActivity(chosen, all, active, (started, totals) => {
      void invoke("activity_strip", {
        server,
        hindi,
        request: { kind: "report", revision, started, totals },
      }).catch(() => {});
    });
  }, [selection, revision, computers, invoke, server, hindi, host]);
  return null;
}
