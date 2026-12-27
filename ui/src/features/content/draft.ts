import { useEffect, useState } from "react";
import { useCurrentServer, useOp, useWorkspace } from "@/engine";
import type { Layer } from "./canvas";

// A tab has its own draft. Two editors must never overwrite each other's unsaved
// changes. An unidentifiable legacy member only gets recovery for this session.
const temporary = new WeakMap<object, string>();
export function useDraftId(name: string) {
  const server = useCurrentServer();
  const ws = useWorkspace();
  const me = useOp("people.me", {}).data;
  if (!me) return null;
  if (!me.device_id && me.role !== "owner" && !temporary.has(server))
    temporary.set(server, crypto.randomUUID());
  return JSON.stringify([
    "content-draft",
    server.id,
    ws.id,
    me.role === "owner" ? "owner" : (me.device_id ?? temporary.get(server)),
    name,
  ]);
}
export function readDraft<T>(key: string): T | null {
  try {
    return JSON.parse(sessionStorage.getItem(key) ?? "null") as T | null;
  } catch {
    return null;
  }
}
export function writeDraft(key: string, body: unknown) {
  try {
    if (body === null) sessionStorage.removeItem(key);
    else sessionStorage.setItem(key, JSON.stringify(body));
    return true;
  } catch {
    return false;
  }
}
export type Doc = {
  steps?: Layer[];
  template?: string;
  preset?: string;
  slots?: Record<string, string>;
  background?: string;
  source?: string;
};
type Change = { body: Doc; index: number };
type Draft = { version: number; body: Doc };
type History = {
  past: Change[];
  next: Change[];
  now: Change;
  restored: boolean;
  base: number;
  // Coalesce slider motion, dragging and typing into a single undo step per gesture.
  action?: string;
  at?: number;
};
export function useDesignDraft(key: string, initial: Doc, version: number) {
  const [history, set] = useState<History>(() => {
    const local = readDraft<Draft>(key);
    const saved =
      local && local.body && Array.isArray(local.body.steps) && Number.isInteger(local.version)
        ? local
        : null;
    return {
      past: [],
      next: [],
      now: { body: saved?.body ?? initial, index: -1 },
      restored: !!saved,
      base: saved?.version ?? version,
    };
  });
  const [stored, storage] = useState(true);
  const { now, past, next, restored, base } = history;
  const dirty = JSON.stringify(now.body) !== JSON.stringify(initial);
  const conflict = dirty && base !== version;
  useEffect(() => {
    const ok = writeDraft(key, dirty ? { version: base, body: now.body } : null);
    if (ok !== stored) queueMicrotask(() => storage(ok));
  }, [key, dirty, base, now.body, stored]);
  function change(body: Doc, action?: string) {
    const at = Date.now();
    set((h) => {
      const same = action && action === h.action && h.at && at - h.at < 550;
      return {
        ...h,
        now: { ...h.now, body },
        restored: false,
        at,
        action,
        next: [],
        past: same ? h.past : [...h.past.slice(-49), h.now],
      };
    });
  }
  function undo() {
    set((h) =>
      h.past.length
        ? {
            ...h,
            action: undefined,
            past: h.past.slice(0, -1),
            now: h.past.at(-1)!,
            next: [h.now, ...h.next],
          }
        : h,
    );
  }
  function redo() {
    set((h) =>
      h.next.length
        ? { ...h, action: undefined, past: [...h.past, h.now], now: h.next[0]!, next: h.next.slice(1) }
        : h,
    );
  }
  const discard = () =>
    set({ past: [], next: [], now: { body: initial, index: -1 }, restored: false, base: version });
  const select = (index: number) => set((h) => ({ ...h, action: undefined, now: { ...h.now, index } }));
  return {
    ...now,
    change,
    undo,
    redo,
    canUndo: !!past.length,
    canRedo: !!next.length,
    select,
    discard,
    dirty,
    conflict,
    restored,
    stored,
  };
}
