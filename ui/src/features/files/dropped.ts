/**
 * The desktop window gives only the paths of what was dropped on it. On the Files screen they are
 * copied into the folder being looked at, and a folder is offered as a link. Only this screen listens:
 * chat takes drops on its own screens.
 */
import { useEffect, useRef } from "react";

type Listen = (event: string, f: (e: { payload: unknown }) => void) => Promise<() => void>;

export function useDroppedPaths(onPaths: (paths: string[]) => void) {
  const latest = useRef(onPaths);
  useEffect(() => {
    latest.current = onPaths;
  });
  useEffect(() => {
    const listen = (window as unknown as { __TAURI__?: { event?: { listen?: Listen } } }).__TAURI__?.event
      ?.listen;
    if (!listen) return;
    let off: (() => void) | undefined;
    let gone = false;
    void listen("files-dropped", ({ payload }) => {
      if (Array.isArray(payload)) latest.current(payload.filter((p): p is string => typeof p === "string"));
    }).then((f) => (gone ? f() : (off = f)));
    return () => {
      gone = true;
      off?.();
    };
  }, []);
}
