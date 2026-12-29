import { useLayoutEffect, useRef } from "react";
import { useEngine, useSignal, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { toast } from "@/kit";
import type { Frame } from "./stream";

type Motion = { kind?: string; type?: string; dx?: number; dy?: number; x?: number; y?: number };

function append(batch: unknown[], event: unknown) {
  const last = batch.at(-1) as Motion | undefined;
  const next = event as Motion;
  if (last?.kind === "wheel" && next.kind === "wheel" && last.x === next.x && last.y === next.y) {
    last.dx = (last.dx ?? 0) + (next.dx ?? 0);
    last.dy = (last.dy ?? 0) + (next.dy ?? 0);
  } else if (last?.type === "mouseMoved" && next.type === "mouseMoved") {
    batch[batch.length - 1] = next;
  } else batch.push(event);
}

type Batch = { events: unknown[]; done: PromiseWithResolvers<void> };

/** One request and one bounded batch waiting for its reply. Only adjacent motion can
 * merge. A failed press must never be retried or followed by a queued submit. */
export class InputQueue {
  private busy = false;
  private pending?: Batch;
  private closed = false;
  private inFlight?: AbortController;

  constructor(
    private dispatch: (events: unknown[], signal: AbortSignal) => Promise<void>,
    private failed: () => void,
  ) {}

  send(events: unknown[]) {
    if (this.closed || (this.busy && !events.length)) return;
    if (!this.busy) {
      this.busy = true;
      const batch = { events, done: Promise.withResolvers<void>() };
      void this.run(batch);
      return batch.done.promise;
    }
    const batch = (this.pending ??= { events: [], done: Promise.withResolvers<void>() });
    const before = batch.events.length;
    for (const event of events) append(batch.events, event);
    // Coalesced motion shares the acknowledgement already being observed.
    if (batch.events.length === before) return;
    if (batch.events.length > 32) this.stop(true);
    return batch.done.promise;
  }

  stop(report = false) {
    if (this.closed) return;
    this.closed = true;
    this.inFlight?.abort();
    this.pending?.done.reject();
    this.pending = undefined;
    if (report) {
      this.failed();
      toast(t("The page could not take your input. Check the tab and try again."));
    }
  }

  private async run(batch: Batch) {
    try {
      this.inFlight = new AbortController();
      await this.dispatch(batch.events, this.inFlight.signal);
      batch.done.resolve();
    } catch {
      batch.done.reject();
      this.stop(true);
    }
    this.inFlight = undefined;
    const next = this.pending;
    this.pending = undefined;
    if (next) void this.run(next);
    else this.busy = false;
  }
}

export function useDirectInput(tab: string, frame: Frame | null, mine: boolean, wake: () => void) {
  const engine = useEngine();
  const status = useStatus();
  const workspace = useWorkspace().id;
  const queue = useRef<InputQueue | null>(null);
  const visit = frame?.document;
  const viewer = frame?.viewer;
  useSignal(tab, (s) => {
    if (s.workspace_id === workspace && (s.kind === "navigated" || s.kind === "person_needed"))
      queue.current?.stop();
  });
  useLayoutEffect(() => {
    if (!mine || !visit) return;
    const stop = () => {
      queue.current?.stop();
      queue.current = null;
    };
    const hidden = () => {
      if (document.hidden) stop();
    };
    document.addEventListener("visibilitychange", hidden);
    window.addEventListener("pagehide", stop);
    return () => {
      document.removeEventListener("visibilitychange", hidden);
      window.removeEventListener("pagehide", stop);
      stop();
    };
  }, [engine, workspace, tab, mine, visit, viewer, status]);
  return (events: unknown[]) => {
    if (!mine || !visit || document.hidden || engine.getStatus() !== status) return;
    queue.current ??= new InputQueue(
      async (events, signal) => {
        if (document.hidden || engine.getStatus() !== status) throw Error();
        const packet = { tab, document: visit, ...(viewer && { viewer }), events };
        await engine.call("browser.input", packet, { workspace, signal });
        if (!signal.aborted) wake();
      },
      () => {
        queue.current = null;
      },
    );
    return queue.current.send(events);
  };
}
