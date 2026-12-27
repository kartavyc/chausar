import { useSyncExternalStore } from "react";
import { clock as clockOf, duration, full, when } from "./format";

// One clock for every relative time on screen, ticking only while something shows one.
const ticks = { s: 1000, m: 30_000 };
function makeClock(every: number) {
  const listeners = new Set<() => void>();
  let now = Date.now();
  let timer: ReturnType<typeof setInterval> | undefined;
  return {
    subscribe(f: () => void) {
      listeners.add(f);
      timer ??= setInterval(() => {
        now = Date.now();
        for (const l of listeners) l();
      }, every);
      return () => {
        listeners.delete(f);
        if (!listeners.size) {
          clearInterval(timer);
          timer = undefined;
        }
      };
    },
    get: () => (timer ? now : (now = Math.floor(Date.now() / every) * every + (every - 1))),
  };
}
const slow = makeClock(ticks.m);
const fast = makeClock(ticks.s);
export const useNow = (precise = false) => {
  const c = precise ? fast : slow;
  return useSyncExternalStore(c.subscribe, c.get);
};

/** "12 min ago", kept current, with the full date on hover and for screen readers. */
export function Time({ at, clock, className }: { at: number; clock?: boolean; className?: string }) {
  const now = useNow();
  return (
    <time dateTime={new Date(at).toISOString()} title={full(at)} className={className}>
      {clock ? clockOf(at) : when(at, now)}
    </time>
  );
}
/** How long something has been going. */
export function Elapsed({ since, className }: { since: number; className?: string }) {
  const now = useNow(true);
  return <span className={`nums ${className ?? ""}`}>{duration(now - since)}</span>;
}
