import type { Insight } from "@/contracts";
import type { Need } from "./use-needs-you";

// A missing receipt calls for investigation before another action. Among
// approvals, put outward or irreversible actions first, then earliest expiry.
// Never use a summary, an agent's wording or a cross-currency comparison.
const consequential = new Set(["send", "spend", "publish", "delete", "admin"]);
export function priority(need: Need) {
  if (need.kind === "wait" && need.wait.key.startsWith("receipt:")) return 0;
  if (need.kind === "approval") {
    if (need.approval.state !== "pending") return 6;
    return consequential.has(need.approval.effect) ? 1 : 2;
  }
  if (need.kind === "overdue" || (need.kind === "stuck" && need.task.overdue)) return 3;
  return 4;
}

export type Ranked = { rank: number; at: number };
export const byPriority = (a: Ranked, b: Ranked) => a.rank - b.rank || a.at - b.at;

/** An approval or task can also appear as a finding. Never drop a
 * separate interrupted action just because it names the same source. */
export function suggestionsFor(items: Insight[], needs: Need[], updates: Set<string>) {
  const approvals = new Set(needs.filter((n) => n.kind === "approval").map((n) => n.key));
  const tasks = new Set(needs.filter((n) => "task" in n).map((n) => n.key));
  return items.filter(
    (item) =>
      item.state === "review" ||
      !item.evidence.some(
        (id) =>
          updates.has(id) ||
          (item.kind === "approval_expiring" && approvals.has(id)) ||
          (item.kind === "stuck_work" && tasks.has(id)),
      ),
  );
}
