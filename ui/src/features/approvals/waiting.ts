import { type QueryClient, QueryClientContext } from "@tanstack/react-query";
import { use, useEffect, useMemo, useState, useSyncExternalStore } from "react";
import type { Approval } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { store, useStore } from "@/kit/store";

// The answer and the result can share a timestamp. Neither a late
// acknowledgement nor an older pending list can reopen a decision.
function stage(state: Approval["state"]) {
  return state === "pending" ? 0 : state === "approved" ? 1 : 2;
}

export function latestDecision(current: Approval, next?: Approval) {
  if (!next || next.id !== current.id || next.workspace_id !== current.workspace_id) return current;
  const advance = stage(next.state) - stage(current.state);
  return advance > 0 || (advance === 0 && next.updated_at >= current.updated_at) ? next : current;
}

function decisions() {
  const answered = store<{ list: Approval[] }>(null, { list: [] });
  function keep(a: Approval) {
    if (a.state === "pending") return;
    const { list } = answered.get();
    const previous = list.find((x) => x.id === a.id && x.workspace_id === a.workspace_id);
    if (previous && latestDecision(previous, a) === previous) return;
    answered.set({ list: [...list.filter((x) => x !== previous), a] });
  }
  return { answered, keep };
}

// Each connection has its own decisions, even when two engines have a
// workspace with the same id after a move.
const sessions = new WeakMap<QueryClient, ReturnType<typeof decisions>>();

export function useDecisions() {
  const client = use(QueryClientContext);
  return useMemo(() => {
    if (!client) return decisions();
    let session = sessions.get(client);
    if (!session) sessions.set(client, (session = decisions()));
    return session;
  }, [client]);
}

const idle = () => () => {};
// A notification panel and the queue underneath it can show the same
// request. Check synchronously too, before React paints the busy state.
export function useSubmitting(
  id: string,
  follow: boolean,
  refetch: (opts: { cancelRefetch: false }) => Promise<unknown>,
) {
  const client = use(QueryClientContext);
  const busy = () =>
    !!client?.isMutating({
      mutationKey: ["approvals.answer"],
      predicate: ({ state: { variables } }) =>
        !!variables && typeof variables === "object" && "id" in variables && variables.id === id,
    });
  const subscribe = follow ? client?.getMutationCache().subscribe : undefined;
  const pending = useSyncExternalStore(subscribe ?? idle, busy, busy);
  // A panel can close before its answer fails, taking its onError callback
  // with it. The surviving copy checks the saved decision before reopening.
  const [checking, setChecking] = useState(false);
  if (follow && pending && !checking) setChecking(true);
  if (!follow && checking) setChecking(false);
  useEffect(() => {
    if (!checking || pending || !follow) return;
    let active = true;
    void refetch({ cancelRefetch: false }).finally(() => {
      if (active) setChecking(false);
    });
    return () => {
      active = false;
    };
  }, [pending, follow, checking, refetch]);
  return { pending: pending || checking, busy: () => checking || busy() };
}

export function useWaiting(history?: Approval[]) {
  const ws = useWorkspace();
  const query = useOp("approvals.list", { state: "pending" });
  const { answered } = useDecisions();
  const { list: kept } = useStore(answered);
  useEffect(() => () => answered.set({ list: [] }), [answered, ws.id]);
  const list = useMemo(() => {
    if (query.error) return [];
    const here = new Map<string, Approval>();
    for (const a of [...(query.data ?? []), ...kept]) {
      if (a.workspace_id !== ws.id) continue;
      const previous = here.get(a.id);
      here.set(a.id, previous ? latestDecision(previous, a) : a);
    }
    // A reconnect may deliver history before the pending list. Use it only
    // for requests already on screen, never to populate the queue.
    for (const a of history ?? []) {
      const previous = here.get(a.id);
      if (previous && a.state !== "pending") here.set(a.id, latestDecision(previous, a));
    }
    return [...here.values()].toSorted((a, b) => b.created_at - a.created_at);
  }, [query.data, query.error, kept, ws.id, history]);
  const pending = list.filter((a) => a.state === "pending");
  return { query, list, pending, count: pending.length };
}
