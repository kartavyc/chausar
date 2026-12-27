import { useQueryClient } from "@tanstack/react-query";
import { type VirtualItem, type Virtualizer } from "@tanstack/react-virtual";
import { useEffect, useLayoutEffect, useState, type RefObject } from "react";
import { useAction, useHas, useWorkspace } from "@/engine";
import { readCountsChanged } from "@/engine/read-counts";
import { useMay } from "@/shell/role";
import type { Transcript } from "./live";

/** In memory for this window only. A transcript belongs to one person, server, workspace and chat.
 * Keep a separate place for the side panel. Dropping the transcript drops both places. */
type Place = { id: string; inset: number; sizes: VirtualItem<string | number>[] };
const places = new WeakMap<Transcript, Map<boolean, Place>>();
export const estimate = 96;

export function usePlaceInChat(store: Transcript, beside: boolean, jump: boolean) {
  const [position] = useState(() => {
    const saved = !jump && places.get(store)?.get(beside);
    if (!saved) return;
    const sizes = new Map(saved.sizes.map((row) => [row.key, row.size]));
    let offset = 0;
    // A different window can prepend or remove rows. Restore the message, not a page number.
    for (const m of store.getList()) {
      if (m.id === saved.id) return { offset: offset + saved.inset, sizes: saved.sizes };
      offset += sizes.get(m.id) ?? estimate;
    }
  });
  return position;
}

type Box = RefObject<HTMLDivElement | null>;
export function useKeepPlace(
  store: Transcript,
  beside: boolean,
  box: Box,
  v: Virtualizer<HTMLDivElement, Element, string | number>,
  hasRows: boolean,
  restore: boolean,
) {
  useLayoutEffect(() => {
    const el = box.current;
    if (!el || !hasRows) return;
    if (!restore) v.scrollToEnd();
    return () => {
      // Capture once on leaving. Reading the first mounted node would select an overscan row.
      if (el.clientHeight === 0) return;
      const item = v.getVirtualItemForOffset(el.scrollTop);
      const marks = places.get(store) ?? new Map<boolean, Place>();
      if (!item || typeof item.key !== "string" || el.scrollHeight - el.clientHeight - el.scrollTop <= 80) {
        marks.delete(beside);
        return;
      }
      marks.set(beside, {
        id: item.key,
        inset: Math.max(0, el.scrollTop - item.start),
        sizes: v.takeSnapshot(),
      });
      places.set(store, marks);
    };
  }, [store, beside, box, v, hasRows, restore]);
}

/** An open window is not evidence that the person reached the newest reply. Only advance
 * through the exact message visible in a focused window, even if more arrive in flight. */
export function useReadThrough(id: string, newest: string | undefined, end: Box, box: Box) {
  const can = useMay("conversations.read");
  const { id: ws } = useWorkspace();
  const client = useQueryClient();
  const { mutate } = useAction("conversations.read", {
    quiet: true,
    onSuccess: () => readCountsChanged(client, ws),
  });
  useEffect(() => {
    const root = box.current;
    const target = end.current;
    if (!newest || !can || !target || !root) return;
    let timer = 0;
    let sent = false;
    const check = () => {
      window.clearTimeout(timer);
      if (sent || document.visibilityState !== "visible" || !document.hasFocus()) return;
      timer = window.setTimeout(() => {
        const bottom = target.getBoundingClientRect().bottom;
        const frame = root.getBoundingClientRect();
        if (
          !sent &&
          bottom > frame.top &&
          bottom <= frame.bottom + 1 &&
          document.hasFocus() &&
          document.visibilityState === "visible"
        ) {
          sent = true;
          mutate(
            { id, message_id: newest, advance_only: true },
            {
              onError: () => {
                sent = false;
              },
            },
          );
        }
      }, 150);
    };
    const observer = new IntersectionObserver(check, { root, threshold: 1 });
    observer.observe(target);
    document.addEventListener("visibilitychange", check);
    window.addEventListener("focus", check);
    return () => {
      observer.disconnect();
      window.clearTimeout(timer);
      window.removeEventListener("focus", check);
      document.removeEventListener("visibilitychange", check);
    };
  }, [can, id, newest, end, box, mutate]);
}

// Only the foreground chat route counts. History, decisions and previews may
// fetch the same conversation without the person ever opening the transcript.
export function useRoutineVisit(id: string | undefined) {
  const allowed = useMay("conversations.visit");
  const available = useHas("conversations.visit");
  const { id: workspace } = useWorkspace();
  const client = useQueryClient();
  const { mutate } = useAction("conversations.visit", {
    onSuccess: () => readCountsChanged(client, workspace),
  });
  useEffect(() => {
    if (!id || !available || !allowed) return;
    let sent = false;
    const visit = () => {
      if (sent || document.visibilityState !== "visible" || !document.hasFocus()) return;
      sent = true;
      mutate(
        { id },
        {
          onError: () => {
            sent = false;
          },
        },
      );
    };
    visit();
    document.addEventListener("visibilitychange", visit);
    window.addEventListener("focus", visit);
    return () => {
      document.removeEventListener("visibilitychange", visit);
      window.removeEventListener("focus", visit);
    };
  }, [allowed, available, id, mutate, workspace]);
}
