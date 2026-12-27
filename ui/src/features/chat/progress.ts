import type { ActiveRun, Agent, Conversation } from "@/engine";
import { t } from "@/i18n";

/** Several agents can share a chat. Never describe a pending or blocked turn as live work. */
export function progress(c: Conversation, asleep: boolean, byId: ReadonlyMap<string, Agent>) {
  const runs = c.active;
  const run =
    runs.find(busy) ??
    runs.find((r) => r.state === "blocked") ??
    runs.find((r) => r.state === "waiting") ??
    runs[0];
  if (c.state === "archived") return { state: "archived" as const, run: undefined };
  if (asleep && (run || c.queued)) return { state: "asleep" as const, run };
  // Pausing stops the next delivery. A turn that already started can still finish.
  if (c.state === "paused" && (!run || run.state === "queued")) return { state: "paused" as const, run };
  if (run?.state === "queued" && byId.get(run.agent_id)?.state === "paused")
    return { state: "agentPaused" as const, run };
  return { state: run?.state ?? (c.queued ? ("queued" as const) : null), run };
}

export const busy = (r: Pick<ActiveRun, "state">) => r.state === "working" || r.state === "checking";

export function progressLabel(state: ReturnType<typeof progress>["state"]) {
  switch (state) {
    case "working":
      return t("Working");
    case "checking":
      return t("Checking");
    case "blocked":
      return t("Blocked");
    case "waiting":
      return t("Waiting");
    case "queued":
      return t("Queued");
    case "paused":
      return t("Paused");
    case "agentPaused":
      return t("Agent paused");
    case "asleep":
      return t("Business asleep");
    case "archived":
      return t("Archived");
    default:
      return null;
  }
}
