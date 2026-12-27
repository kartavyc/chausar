/**
 * What waits for a yes, plus what was just answered here. An answered card stays where it was until
 * the person leaves, so they see it happen instead of seeing it vanish.
 */
import { useEffect, useMemo } from "react";
import type { Approval } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { store, useStore } from "@/kit";

const answered = store<{ list: Approval[] }>(null, { list: [] });
export const keepAnswered = (a: Approval) =>
  answered.set((v) => ({ list: [...v.list.filter((x) => x.id !== a.id), a] }));

export function useWaiting() {
  const ws = useWorkspace();
  const query = useOp("approvals.list", { state: "pending" });
  const { list: kept } = useStore(answered);
  useEffect(() => () => answered.set({ list: [] }), []);
  const list = useMemo(() => {
    const pending = query.data ?? [];
    const here = new Set(pending.map((a) => a.id));
    return [...pending, ...kept.filter((a) => a.workspace_id === ws.id && !here.has(a.id))].toSorted(
      (a, b) => b.created_at - a.created_at,
    );
  }, [query.data, kept, ws.id]);
  return { query, list, count: query.data?.length ?? 0 };
}
