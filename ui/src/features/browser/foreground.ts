import { useCallback, useLayoutEffect, useRef, useState } from "react";
import { useCall, useHas, useSignal, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { toast } from "@/kit";

type Borrow = { lease?: string; tail: Promise<void> };

/** The first press and its release can arrive before the first reply from a remote engine.
 * Preserve their order. A view that has gone away only returns its own lease. */
export function useForeground(tab: string, generation: string | undefined) {
  const available = useHas("browser.foreground") && !!generation;
  const workspace = useWorkspace().id;
  const call = useCall();
  const current = useRef<Borrow | null>(null);
  const [active, setActive] = useState(false);
  const release = useCallback(() => {
    const view = current.current;
    current.current = null;
    setActive(false);
    if (!view) return;
    void view.tail.then(async () => {
      if (view.lease) {
        await call("browser.foreground", { tab, lease: view.lease, release: true }).catch(() => {});
      }
    });
  }, [tab, call]);
  const send = useCallback(
    (events: unknown[], start = false) => {
      if (!available || document.hidden) return;
      if (!current.current && start) current.current = { tail: Promise.resolve() };
      const view = current.current;
      if (!view) return;
      view.tail = view.tail.then(async () => {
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
    [available, call, generation, release, tab],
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
