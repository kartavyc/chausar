import { useCallback, useEffect, useState } from "react";
import type { Tab } from "@/contracts";
import { useEngine, useStatus, useWorkspace } from "@/engine";

export type Frame = { document?: string; data: string; width: number; height: number };

/** A still page may offer just one image. Connect the listener first. Only one watch may
 * be outstanding for this view, including while an earlier request is completing. */
export function useLiveFrame(tab: Tab) {
  const [paused, setPaused] = useState(false);
  const engine = useEngine();
  const status = useStatus();
  const workspace = useWorkspace().id;
  const [attempt, retry] = useState(0);
  const [frame, show] = useState<Frame | null>(null);
  const [failed, fail] = useState(false);
  const id = tab.id;
  const pause = useCallback((stop: boolean) => {
    setPaused(stop);
    if (stop) {
      // Never let a click after returning from the reader land on a stale picture.
      show(null);
      fail(false);
      retry(0);
    }
  }, []);
  useEffect(() => {
    if (paused || status.state !== "online" || tab.state === "closed") return;
    let active = true;
    let watching = false;
    let received = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const current = () => active && engine.getStatus() === status;
    const stop = () => {
      if (!watching) return;
      watching = false;
      if (engine.getStatus() === status)
        void engine.call("browser.watch", { tab: id, on: false }, { workspace }).catch(() => {});
    };
    const waitForFrame = () => {
      clearTimeout(timer);
      timer = setTimeout(() => {
        if (!current() || received) return;
        if (!attempt) retry(1);
        else fail(true);
      }, 2200);
    };
    const off = engine.onSignal(id, (s) => {
      if (!current() || s.workspace_id !== workspace || s.channel !== id) return;
      if (s.kind === "navigated") {
        received = false;
        show(null);
        if (watching) waitForFrame();
        return;
      }
      if (s.kind !== "frame") return;
      received = true;
      clearTimeout(timer);
      fail(false);
      show(s.data as Frame);
    });
    const start = async () => {
      try {
        // The engine normally batches subscriptions. Wait for acknowledgement before
        // asking a restored browser to send its first frame.
        const ready = await engine.confirmSubscriptions();
        if (!current()) return;
        if (!ready) {
          fail(true);
          return;
        }
        await engine.call("browser.watch", { tab: id, on: true }, { workspace });
        watching = true;
        if (!current()) return stop();
        if (!received) waitForFrame();
      } catch {
        if (current()) {
          show(null);
          fail(true);
        }
      }
    };
    void start();
    return () => {
      active = false;
      clearTimeout(timer);
      off();
      stop();
    };
  }, [id, tab.state, status, workspace, engine, attempt, paused]);
  return {
    pause,
    frame: !paused && status.state === "online" && tab.state !== "closed" ? frame : null,
    failed,
    retry: () => {
      fail(false);
      retry((x) => x + 1);
    },
  };
}
