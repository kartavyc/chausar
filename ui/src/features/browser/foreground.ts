import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { type Engine, useCall, useEngine, useHas, useSignal, useWorkspace } from "@/engine";
import { InputQueue } from "./input";

type Borrow = { lease?: string; queue: InputQueue };

// A new view of the same tab can mount before the old view has returned its lease.
const queues = new WeakMap<Engine, Map<string, Promise<void>>>();

function enqueue(engine: Engine, key: string, run: () => Promise<void>) {
  let tabs = queues.get(engine);
  if (!tabs) queues.set(engine, (tabs = new Map()));
  const tail = (tabs.get(key) ?? Promise.resolve()).then(run);
  const settled = tail.catch(() => {});
  tabs.set(key, settled);
  void settled.then(() => {
    if (tabs.get(key) === settled) tabs.delete(key);
  });
  return tail;
}

/** The first press and its release can arrive before the first reply from a remote engine.
 * Preserve their order. A view that has gone away only returns its own lease. */
export function useForeground(tab: string, generation: string | undefined, viewer?: string) {
  const available = useHas("browser.foreground") && !!generation;
  const workspace = useWorkspace().id;
  const engine = useEngine();
  const key = JSON.stringify([workspace, tab]);
  const call = useCall();
  const current = useRef<Borrow | null>(null);
  const [active, setActive] = useState(false);
  const release = useCallback(() => {
    const view = current.current;
    current.current = null;
    setActive(false);
    if (!view) return;
    view.queue.stop();
    void enqueue(engine, key, async () => {
      if (view.lease) {
        await call("browser.foreground", { tab, lease: view.lease, release: true }).catch(() => {});
      }
    });
  }, [engine, key, tab, call]);
  const send = useCallback(
    (events: unknown[], start = false) => {
      if (!available || document.hidden) return;
      if (!current.current && start) {
        const status = engine.getStatus();
        const view: Borrow = {
          queue: new InputQueue(
            (events) =>
              enqueue(engine, key, async () => {
                if (view !== current.current || engine.getStatus() !== status || document.hidden) return;
                const packet = {
                  tab,
                  document: generation,
                  lease: view.lease,
                  ...(viewer && { viewer }),
                  events,
                };
                const answer = await call("browser.foreground", packet);
                view.lease = answer.lease;
                if (view === current.current) setActive(true);
              }),
            release,
          ),
        };
        current.current = view;
      }
      void current.current?.queue.send(events)?.catch(() => {});
    },
    [available, call, engine, generation, key, release, tab, viewer],
  );
  // Drop the queue immediately, even when the navigation and replacement
  // picture are batched into one render. A late reply only returns its own lease.
  useSignal(tab, (s) => {
    if (s.workspace_id === workspace && (s.kind === "navigated" || s.kind === "person_needed")) release();
  });
  useLayoutEffect(() => {
    if (!available) return;
    const hidden = () => {
      if (document.hidden) release();
    };
    const timer = window.setInterval(() => {
      if (current.current?.lease) send([]);
    }, 10000);
    document.addEventListener("visibilitychange", hidden);
    window.addEventListener("pagehide", release);
    return () => {
      window.clearInterval(timer);
      document.removeEventListener("visibilitychange", hidden);
      window.removeEventListener("pagehide", release);
      release();
    };
  }, [available, release, send]);
  return { available, active, send, release };
}
