import type { Query, QueryClient } from "@tanstack/react-query";
import type { Engine } from "./client";
import { affects } from "./topics";

export function listenForQueryEvents(client: QueryClient, engine: Pick<Engine, "onEvent">) {
  let waiting = new Set<string>();
  let approvals = new Set<string>();
  let timer: ReturnType<typeof setTimeout> | undefined;

  // A burst of events becomes one round of refetching.
  const flush = async () => {
    const topics = [...waiting];
    const changed = approvals;
    waiting = new Set();
    approvals = new Set();
    timer = undefined;

    const changedApproval = ({ queryKey: [op, workspace, input] }: Query) =>
      op === "approvals.get" &&
      input !== null &&
      typeof input === "object" &&
      "id" in input &&
      changed.has(JSON.stringify([workspace, input.id]));

    const listens = (q: Query, topic: string) => {
      const depends = q.meta?.topics as string[] | "all" | undefined;
      return depends !== undefined && affects(depends, { topic });
    };

    if (changed.size) {
      // Invalidation reuses an in-flight first read. Cancel it before refetching so a
      // snapshot taken before this event cannot clear the invalidation when it arrives.
      await client.cancelQueries({
        queryKey: ["approvals.get"],
        // A view with its own event listener may already have started a fresh, revision-keyed read.
        predicate: (q) => q.state.data === undefined && listens(q, "approvals") && changedApproval(q),
      });
    }

    void client.invalidateQueries({
      predicate: (q) =>
        topics.some(
          (topic) =>
            listens(q, topic) &&
            (topic !== "approvals" || q.queryKey[0] !== "approvals.get" || changedApproval(q)),
        ),
    });
  };

  const off = engine.onEvent((e) => {
    waiting.add(e.topic);
    if (e.topic === "approvals") approvals.add(JSON.stringify([e.workspace_id, e.entity_id]));
    timer ??= setTimeout(() => void flush(), 40);
  });
  return () => {
    off();
    clearTimeout(timer);
  };
}
