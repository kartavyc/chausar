import { useQueries } from "@tanstack/react-query";
import { opQuery, useEngine, useOperations, useWorkspace } from "@/engine";
import { prefs } from "@/kit/prefs";
import { useStore } from "@/kit/store";
import type { Feature } from "./feature";
import { features } from "./features";
import { useOwner } from "./role";
import { usePlace } from "./router";

export type Area = Feature & {
  /** In the sidebar. Otherwise it waits under "More" and in search. */
  shown: boolean;
  pinned: boolean;
  active: boolean;
};

export const coreAreas = new Set(["plans", "inbox", "work", "workflows", "dashboards", "files", "content"]);

export const isAt = (f: Feature, path: string) =>
  f.path === "/" ? path === "/" : path === f.path || path.startsWith(`${f.path}/`);

/** Areas this engine supports, and whether each has earned a place in the sidebar yet. */
export function useAreas(): Area[] {
  const { data: ops } = useOperations();
  const engine = useEngine();
  const workspace = useWorkspace().id;
  const pinned = useStore(prefs, (p) => p.pinned);
  const { path } = usePlace();
  const owner = useOwner();
  const able = features.filter((f) => (!f.ownerOnly || owner) && f.needs.every((n) => ops?.has(n)));
  const asking = able.filter((f) => !coreAreas.has(f.id) && f.inUse && ops?.has(f.inUse.op));
  const answers = useQueries({
    queries: asking.map((f) => ({
      ...opQuery(engine, workspace, f.inUse!.op, f.inUse!.input as never),
      staleTime: Infinity,
    })),
  });
  return able.map((f) => {
    const i = asking.indexOf(f);
    const out = i >= 0 ? answers[i]?.data : undefined;
    const used = coreAreas.has(f.id) || !f.inUse || (out !== undefined && f.inUse.when(out));
    const isPinned = pinned.includes(f.id);
    const active = isAt(f, path);
    return { ...f, pinned: isPinned, active, shown: used || isPinned || active };
  });
}

export function togglePin(id: string) {
  prefs.set((p) => ({
    ...p,
    pinned: p.pinned.includes(id) ? p.pinned.filter((x) => x !== id) : [...p.pinned, id],
  }));
}
