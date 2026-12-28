/**
 * Addresses are the app's state: any screen can be opened in another window, bookmarked or sent to
 * another device on the same engine. Small on purpose; features declare routes, the shell matches.
 */
import { type ComponentProps, useMemo, useSyncExternalStore } from "react";

export type Place = { path: string; query: URLSearchParams; index: number; length: number };

const listeners = new Set<() => void>();
let length = 0;
let stepping = false;
const indexNow = () => (window.history.state as { i?: number } | null)?.i ?? 0;
let place: Place = read();

function read(): Place {
  if (typeof window === "undefined") return { path: "/", query: new URLSearchParams(), index: 0, length: 0 };
  const index = indexNow();
  length = Math.max(length, index);
  return {
    path: window.location.pathname,
    query: new URLSearchParams(window.location.search),
    index,
    length,
  };
}
function changed() {
  place = read();
  for (const l of listeners) l();
}
if (typeof window !== "undefined")
  window.addEventListener("popstate", () => {
    stepping = false;
    changed();
  });

export function go(to: string, opts: { replace?: boolean } = {}) {
  const now = window.location.pathname + window.location.search;
  if (to === now) return;
  const state = window.history.state;
  const visit = state?.computerVisit;
  const next =
    visit && new URLSearchParams(window.location.search).get("computer") === visit
      ? new URL(to, window.location.href)
      : undefined;
  // Tabs, panels and file views update the query string of an already verified visit.
  const keepVisit =
    next?.pathname === window.location.pathname && next.searchParams.get("computer") === visit;
  const history = keepVisit ? state : {};
  if (opts.replace) {
    window.history.replaceState({ ...history, i: indexNow() }, "", to);
  } else {
    length = indexNow() + 1;
    window.history.pushState({ ...history, i: length }, "", to);
  }
  changed();
}
function step(direction: -1 | 1) {
  if (window.__TAURI__) {
    const index = indexNow();
    // A traversal commits asynchronously. Keep other desktop history controls
    // from queuing a second step against the same entry.
    if (stepping || (direction < 0 ? index <= 0 : index >= length)) return;
    stepping = true;
  }
  if (direction < 0) window.history.back();
  else window.history.forward();
}
export const back = () => step(-1);
export const forward = () => step(1);

export function usePlace(): Place {
  return useSyncExternalStore(
    (f) => {
      listeners.add(f);
      return () => void listeners.delete(f);
    },
    () => place,
  );
}
/** One value in the query string, for filters, tabs and the open item. `null` removes it. */
export function useQueryValue(key: string): [string | null, (v: string | null, push?: boolean) => void] {
  const { query } = usePlace();
  return [
    query.get(key),
    (v, push = false) => {
      const q = new URLSearchParams(window.location.search);
      if (v === null || v === "") q.delete(key);
      else q.set(key, v);
      const s = q.toString();
      go(window.location.pathname + (s ? `?${s}` : ""), { replace: !push });
    },
  ];
}

/** `/agents/:id` against `/agents/agt_1` gives `{ id: "agt_1" }`. */
export function match(pattern: string, path: string): Record<string, string> | null {
  const a = pattern.split("/").filter(Boolean);
  const b = path.split("/").filter(Boolean);
  const out: Record<string, string> = {};
  if (a.at(-1) === "*") {
    out.rest = b.slice(a.length - 1).join("/");
    a.pop();
    if (b.length < a.length) return null;
  } else if (a.length !== b.length) return null;
  for (const [i, part] of a.entries()) {
    const got = b[i] ?? "";
    if (part.startsWith(":")) out[part.slice(1)] = decodeURIComponent(got);
    else if (part !== got) return null;
  }
  return out;
}
export function usePath(pattern: string) {
  const { path } = usePlace();
  return useMemo(() => match(pattern, path), [pattern, path]);
}

/** An in-app link. Modified clicks open a new window, as on the web. */
export function Link({ to, onClick, ...rest }: Omit<ComponentProps<"a">, "href"> & { to: string }) {
  return (
    <a
      href={to}
      onClick={(e) => {
        onClick?.(e);
        if (e.defaultPrevented || e.metaKey || e.ctrlKey || e.shiftKey || e.button !== 0) return;
        e.preventDefault();
        go(to);
      }}
      {...rest}
    />
  );
}
