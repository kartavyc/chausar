import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { type Engine, useCall, useEngine, useHas, useSignal, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { toast } from "@/kit";

type Borrow = { lease?: string };

// A new view of the same tab can mount before the old view has returned its lease.
const queues = new WeakMap<Engine, Map<string, Promise<void>>>();

function enqueue(engine: Engine, key: string, run: () => Promise<void>) {
  let tabs = queues.get(engine);
  if (!tabs) queues.set(engine, (tabs = new Map()));
  const tail = (tabs.get(key) ?? Promise.resolve()).then(run);
  tabs.set(key, tail);
  void tail.then(() => {
    if (tabs.get(key) === tail) tabs.delete(key);
  });
}

/** The first press and its release can arrive before the first reply from a remote engine.
 * Preserve their order. A view that has gone away only returns its own lease. */
export function useForeground(tab: string, generation: string | undefined) {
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
    enqueue(engine, key, async () => {
      if (view.lease) {
        await call("browser.foreground", { tab, lease: view.lease, release: true }).catch(() => {});
      }
    });
  }, [engine, key, tab, call]);
  const send = useCallback(
    (events: unknown[], start = false) => {
      if (!available || document.hidden) return;
      if (!current.current && start) current.current = {};
      const view = current.current;
      if (!view) return;
      enqueue(engine, key, async () => {
        if (view !== current.current) return;
        try {
          const packet = { tab, document: generation, lease: view.lease, events };
          const answer = await call("browser.foreground", packet);
          view.lease = answer.lease;
          if (view === current.current) setActive(true);
        } catch {
          if (view === current.current) {
            release();
            toast(t("The page could not take your input. Check the tab and try again."));
          }
        }
      });
    },
    [available, call, engine, generation, key, release, tab],
  );
  // Drop the queue immediately, even when the navigation and replacement
  // picture are batched into one render. A late reply only returns its own lease.
  useSignal(tab, (s) => {
    if (s.workspace_id === workspace && s.kind === "navigated") release();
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
