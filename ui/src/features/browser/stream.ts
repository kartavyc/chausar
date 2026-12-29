import { useCallback, useEffect, useRef, useState } from "react";
import type { Tab } from "@/contracts";
import { useEngine, useStatus, useWorkspace } from "@/engine";

export function privateEntry(tab: Tab) {
  return tab.state === "asked" || (tab.state === "person" && (tab.reason != null || !!tab.checkout));
}

export type Frame = {
  viewer?: string;
  document?: string;
  origin?: string;
  data: string;
  width: number;
  height: number;
};

/** A still page may offer just one image. Connect the listener first. Only one watch may
 * be outstanding for this view, including while an earlier request is completing. */
export function useLiveFrame(tab: Tab, mayShowPrivate = false, floating = false) {
  const [paused, setPaused] = useState(false);
  const [hidden, hide] = useState(document.hidden);
  const engine = useEngine();
  const status = useStatus();
  const workspace = useWorkspace().id;
  const privateActivity = useRef<() => void>(undefined);
  const wake = useCallback(() => privateActivity.current?.(), []);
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
    if (personal || floating) return;
    const visibility = () => {
      hide(document.hidden);
      if (document.hidden) setPicture(null);
    };
    document.addEventListener("visibilitychange", visibility);
    visibility();
    return () => document.removeEventListener("visibilitychange", visibility);
  }, [personal, floating]);
  const sleeping = !personal && !floating && hidden;
  useEffect(() => {
    if (sleeping || paused || reconnect || stopped || status.state !== "online" || tab.state === "closed")
      return;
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
      let last: Frame | undefined;
      let idle = 0;
      let requested = false;
      const pull = async () => {
        if (!current() || document.hidden || busy) return;
        busy = true;
        requested = false;
        const started = epoch;
        try {
          const request = { tab: id, on: true, private: true };
          const result = (await engine.call("browser.watch", request, { workspace })) as {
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
            if (next.document === last?.document && last.data === next.data) idle++;
            else {
              idle = 0;
              show(next);
            }
            last = next;
            fail(false);
            misses = 0;
          } else {
            show(null);
            last = undefined;
            idle = 0;
            if (++misses >= 15) {
              fail(true);
              return;
            }
          }
          timer = setTimeout(() => void pull(), requested ? 0 : idle >= 5 ? 1200 : 150);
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
      // Keep private JPEGs off the shared cache. Slow down when unchanged, and
      // wake as soon as a direct input has actually reached the page.
      privateActivity.current = () => {
        idle = 0;
        requested = true;
        clearTimeout(timer);
        if (!busy) timer = setTimeout(() => void pull(), 0);
      };
      const visibility = () => {
        epoch++;
        last = undefined;
        idle = 0;
        clearTimeout(timer);
        show(null);
        fail(false);
        misses = 0;
        if (!document.hidden) void pull();
      };
      const off = engine.onSignal(id, (s) => {
        if (!current() || s.channel !== id || s.workspace_id !== workspace || s.kind !== "control") return;
        const by = (s.data as { by?: string })?.by;
        if (by !== "agent" && !(by === "person" && tab.state === "asked")) return;
        active = false;
        last = undefined;
        clearTimeout(timer);
        show(null);
      });
      document.addEventListener("visibilitychange", visibility);
      void pull();
      return () => {
        active = false;
        off();
        privateActivity.current = undefined;
        show(null);
        clearTimeout(timer);
        document.removeEventListener("visibilitychange", visibility);
      };
    }
    // Each mount (including a reconnect to the same engine) owns its own watch.
    const viewer = crypto.getRandomValues(new Uint32Array(4)).join("-");
    let ended = false;
    let inFlight: AbortController | undefined;
    let mode: "starting" | "pull" | "signals" = "starting";
    let pending: Frame | null = null;
    let after = 0;
    let visit = 0;
    let pace: ReturnType<typeof setTimeout> | undefined;
    const stop = () => {
      ended = true;
      inFlight?.abort();
      clearTimeout(timer);
      clearTimeout(pace);
      if (!watching) return;
      watching = false;
      const end = { tab: id, on: false, viewer };
      if (engine.getStatus() === status)
        void engine.call("browser.watch", end, { workspace }).catch(() => {});
    };
    const waitForFrame = () => {
      clearTimeout(timer);
      timer = setTimeout(() => {
        if (!current() || received) return;
        stop();
        if (!attempt) retry(1);
        else fail(true);
      }, 2200);
    };
    const display = (frame: Frame) => {
      if (!frame.document || !frame.data) return;
      received = true;
      clearTimeout(timer);
      fail(false);
      show(frame);
    };
    const off = engine.onSignal(id, (s) => {
      if (!current() || ended || s.workspace_id !== workspace || s.channel !== id) return;
      if (s.kind === "person_needed") {
        stop();
        show(null);
        return;
      }
      if (s.kind === "navigated") {
        visit++;
        pending = null;
        after = 0;
        received = false;
        show(null);
        if (watching) waitForFrame();
        return;
      }
      if (s.kind !== "frame" || mode === "pull") return;
      // Older engines send their first signal before the watch reply.
      if (mode === "starting") pending = s.data as Frame;
      else display(s.data as Frame);
    });
    const pull = async () => {
      const began = visit;
      const start = performance.now();
      try {
        const request = { tab: id, on: true, viewer, ...(watching && { after }) };
        const starting = !watching;
        inFlight = starting ? undefined : new AbortController();
        const reply = (await engine.call("browser.watch", request, {
          workspace,
          signal: inFlight?.signal,
        })) as { serial?: number; frame?: Frame; watching?: boolean };
        inFlight = undefined;
        if (!starting && ended) return;
        watching = reply.watching !== false;
        if (!current() || ended) return stop();
        if (!watching) throw Error();
        if (reply.serial === undefined) {
          mode = "signals";
          if (pending) display(pending);
          pending = null;
        } else {
          mode = "pull";
          pending = null;
          if (began === visit && reply.serial > after) {
            after = reply.serial;
            if (reply.frame) display({ ...reply.frame, viewer });
          }
          // A long poll returns immediately on change. On a fast link limit paints
          // to 20/s. On a slow one, ask again as soon as the previous reply arrives.
          pace = setTimeout(() => void pull(), Math.max(0, 50 - (performance.now() - start)));
        }
        if (!received && !timer) waitForFrame();
      } catch {
        if (current() && !ended) {
          stop();
          show(null);
          fail(true);
        }
      }
    };
    void engine
      .confirmSubscriptions()
      .then((ready) => {
        if (!current() || ended) return;
        if (ready) void pull();
        else fail(true);
      })
      .catch(() => {
        if (current()) fail(true);
      });
    return () => {
      active = false;
      off();
      stop();
    };
  }, [id, tab.state, status, workspace, engine, attempt, paused, personal, reconnect, stopped, sleeping]);
  return {
    pause,
    wake,
    frame:
      !sleeping &&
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
