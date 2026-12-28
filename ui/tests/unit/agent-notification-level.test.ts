import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { expect, it, vi } from "vitest";
import { type Agent, EngineError } from "@/engine";
import { reloadNotificationLevel } from "@/features/agents/notification-level";

const agent: Agent = {
  id: "kiran",
  name: "Kiran",
  workspace_id: "fixture",
  lead: false,
  pinned: false,
  hidden: false,
  position: 0,
  state: "active",
  origin: "owner",
  activity: "idle",
  unread: 0,
  created_at: 0,
  updated_at: 0,
  notify: "needs_you",
};

function notificationQuery() {
  const queryFn = vi.fn<() => Promise<Agent>>();
  const observer = new QueryObserver<Agent, EngineError>(new QueryClient(), {
    queryKey: ["agents.get", agent.workspace_id, { id: agent.id }],
    queryFn,
    initialData: agent,
    staleTime: Infinity,
    retry: false,
  });
  return { observer, queryFn };
}

it("starts a fresh read and ignores an older reply that arrives after recovery", async () => {
  const { observer, queryFn } = notificationQuery();
  const older = Promise.withResolvers<Agent>();
  const fresh = Promise.withResolvers<Agent>();
  queryFn.mockReturnValueOnce(older.promise).mockReturnValueOnce(fresh.promise);

  const background = observer.refetch();
  const recovery = reloadNotificationLevel(observer.refetch);
  expect(queryFn).toHaveBeenCalledTimes(2);
  fresh.resolve({ ...agent, notify: "everything" });
  await expect(recovery).resolves.toBe(true);

  older.resolve(agent);
  await background;
  expect(observer.getCurrentResult().data?.notify).toBe("everything");
});

it.each(["success", "failure"])(
  "waits for a live refresh started as the reload settles (%s)",
  async (outcome) => {
    const { observer, queryFn } = notificationQuery();
    const fresh = Promise.withResolvers<Agent>();
    const live = Promise.withResolvers<Agent>();
    queryFn.mockReturnValueOnce(fresh.promise).mockReturnValueOnce(live.promise);
    const stop = observer.subscribe((result) => {
      if (!result.isFetching && result.isSuccess && result.data.notify === "everything") {
        void observer.refetch();
      }
    });
    try {
      const settled = vi.fn<(loaded: boolean) => void>();
      const recovery = reloadNotificationLevel(observer.refetch).then(settled);
      fresh.resolve({ ...agent, notify: "everything" });
      await vi.waitFor(() => expect(queryFn).toHaveBeenCalledTimes(2));
      expect(settled).not.toHaveBeenCalled();

      if (outcome === "success") live.resolve({ ...agent, notify: "nothing" });
      else live.reject(new EngineError({ code: "not_found", message: "Agent unavailable" }));
      await recovery;

      expect(settled).toHaveBeenCalledExactlyOnceWith(outcome === "success");
      expect(queryFn).toHaveBeenCalledTimes(2);
      if (outcome === "success") expect(observer.getCurrentResult().data?.notify).toBe("nothing");
    } finally {
      stop();
    }
  },
);
