import { useCallback, useEffect, useState } from "react";
import type { Tab } from "@/contracts";
import { useEngine, useStatus, useWorkspace } from "@/engine";

export function privateEntry(tab: Tab) {
  return tab.state === "asked" || (tab.state === "person" && (tab.reason != null || !!tab.checkout));
}

export type Frame = { document?: string; origin?: string; data: string; width: number; height: number };

/** A still page may offer just one image. Connect the listener first. Only one watch may
 * be outstanding for this view, including while an earlier request is completing. */
export function useLiveFrame(tab: Tab, mayShowPrivate = false) {
  const [paused, setPaused] = useState(false);
  const engine = useEngine();
  const status = useStatus();
  const workspace = useWorkspace().id;
  const [attempt, retry] = useState(0);
  const [picture, setPicture] = useState<{ status: typeof status; frame: Frame } | null>(null);
  const [stopped, setStopped] = useState(false);
  const [failed, fail] = useState(false);
  const id = tab.id;
  const personal = privateEntry(tab);
  const reconnect = personal && status.state === "online" && !mayShowPrivate;
  const pause = useCallback((stop: boolean) => {
    setPaused(stop);
    if (stop) {
      // Never let a click after returning from the reader land on a stale picture.
      setPicture(null);
      fail(false);
      retry(0);
    }
  }, []);
  useEffect(() => {
    if (paused || reconnect || stopped || status.state !== "online" || tab.state === "closed") return;
    const show = (frame: Frame | null) => setPicture(frame ? { status, frame } : null);
    let active = true;
    let watching = false;
    let received = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const current = () => active && engine.getStatus() === status;
    // Requested handoffs never use workspace signals. Only the direct owner
    // receives an image, in the reply to this single outstanding request.
    if (personal) {
      let misses = 0;
      let epoch = 0;
      let busy = false;
      const pull = async () => {
        if (!current() || document.hidden || busy) return;
        busy = true;
        const started = epoch;
        try {
          const result = (await engine.call("browser.watch", { tab: id, on: true }, { workspace })) as {
            watching?: boolean;
            private_frame?: Frame | null;
          };
          if (result.watching) {
            // Hand-back won the race. Balance the ordinary watch we just started.
            if (engine.getStatus() === status)
              void engine.call("browser.watch", { tab: id, on: false }, { workspace }).catch(() => {});
            if (current()) {
              show(null);
              fail(true);
            }
            return;
          }
          if (!current() || started !== epoch) return;
          const next = result.private_frame;
          if (next?.document && next.data) {
            show(next);
            fail(false);
            misses = 0;
          } else {
            show(null);
            if (++misses >= 15) {
              fail(true);
              return;
            }
          }
          timer = setTimeout(() => void pull(), 150);
        } catch (error) {
          if (current() && started === epoch) {
            const failure = error as { data?: { private_session_ended?: boolean } } | null;
            setStopped(failure?.data?.private_session_ended === true);
            show(null);
            fail(true);
          }
        } finally {
          busy = false;
          if (current() && started !== epoch && !document.hidden) void pull();
        }
      };
      const visibility = () => {
        epoch++;
        clearTimeout(timer);
        show(null);
        fail(false);
        misses = 0;
        if (!document.hidden) void pull();
      };
      document.addEventListener("visibilitychange", visibility);
      void pull();
      return () => {
        active = false;
        show(null);
        clearTimeout(timer);
        document.removeEventListener("visibilitychange", visibility);
      };
    }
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
  }, [id, tab.state, status, workspace, engine, attempt, paused, personal, reconnect, stopped]);
  return {
    pause,
    frame:
      !paused &&
      !reconnect &&
      status.state === "online" &&
      tab.state !== "closed" &&
      picture?.status === status
        ? picture.frame
        : null,
    failed,
    reconnect,
    disconnected: personal && status.state !== "online",
    stopped,
    retry: () => {
      setPicture(null);
      setStopped(false);
      fail(false);
      retry((x) => x + 1);
    },
  };
}
