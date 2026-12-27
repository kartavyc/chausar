import { useCurrentServer, useOp, useWorkspace } from "@/engine";
import { store, useStore, type Store } from "@/kit";

/** A draft is bound to what was actually in the editor when typing started.
 * A preview refresh must never advance this base or redirect the write. */
export type Draft = { id: string; path: string; version: number; text: string };
type State = { entries: Draft[]; memoryOnly: boolean };
const shelves = new Map<string, Store<State>>();
const visitors = new WeakMap<object, string>();
function read(key: string): Draft[] {
  try {
    const raw: unknown = JSON.parse(sessionStorage.getItem(key) ?? "[]");
    if (Array.isArray(raw))
      return raw.filter(
        (d): d is Draft =>
          d &&
          typeof d.id === "string" &&
          typeof d.path === "string" &&
          Number.isSafeInteger(d.version) &&
          d.version > 0 &&
          typeof d.text === "string",
      );
  } catch {
    /* Private windows can disallow storage. Keep drafts in memory instead. */
  }
  return [];
}

/** Same server, same workspace, same person, same window. Never include
 * file bodies in URLs, persistent preferences, or the shared query cache. */
export function useFileDrafts() {
  const server = useCurrentServer();
  const workspace = useWorkspace();
  const me = useOp("people.me", {}).data;
  if (!visitors.has(server)) visitors.set(server, crypto.randomUUID());
  const device = me?.role === "owner" ? "owner" : (me?.device_id ?? visitors.get(server));
  const key = "chausar.fileDrafts." + JSON.stringify([server.id, workspace.id, device]);
  if (!shelves.has(key)) shelves.set(key, store<State>(null, { entries: read(key), memoryOnly: false }));
  const shelf = shelves.get(key)!;
  const state = useStore(shelf);
  const update = (entries: Draft[]) => {
    let memoryOnly = false;
    try {
      if (entries.length) sessionStorage.setItem(key, JSON.stringify(entries));
      else sessionStorage.removeItem(key);
    } catch {
      memoryOnly = true;
      // Never revive a stale draft from a previous successful write.
      try {
        sessionStorage.removeItem(key);
      } catch {
        /* blocked */
      }
    }
    shelf.set({ entries, memoryOnly });
  };
  const put = (d: Draft) => {
    const current = shelf.get().entries;
    const next = current.some((x) => x.id === d.id)
      ? current.map((x) => (x.id === d.id ? d : x))
      : [...current, d];
    update(next);
  };
  const remove = (d: Draft) => {
    // A delayed save response must not discard edits made in the meantime.
    const current = shelf.get().entries;
    if (current.includes(d)) update(current.filter((x) => x !== d));
  };
  return { ...state, put, remove, key };
}
