import type { WorkflowDraft } from "@/contracts";
import { sameValue } from "./drafts";
import { type Def, find } from "./model";

/** An older response must never bring back a superseded or stopped suggestion. */
export function latestDraft(old: WorkflowDraft | undefined, next: WorkflowDraft, id: string) {
  if (next.id !== id) return old;
  if (!old || next.updated_at > old.updated_at) return next;
  if (next.updated_at === old.updated_at && old.state === "writing" && next.state !== "writing") return next;
  return old;
}

/** Only mark steps still showing the definition that the agent was asked to change. */
export function agentFocus(base: Def, current: Def, draft: WorkflowDraft): string[] {
  if (!sameValue(base, current) || !["writing", "ready"].includes(draft.state)) return [];
  return [
    ...new Set(
      (draft.draft?.changes ?? [])
        .filter((c) => c.node && c.kind !== "added" && find(current, c.node))
        .map((c) => c.node as string),
    ),
  ];
}
