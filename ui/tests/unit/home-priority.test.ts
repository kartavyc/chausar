import { describe, expect, it } from "vitest";
import type { Approval, Effect, Insight } from "@/contracts";
import type { Need } from "@/features/home/use-needs-you";
import { byPriority, priority, suggestionsFor } from "@/features/home/priority";
import { checkHome } from "@/features/home/checks";

const approval = (effect: Effect, state: Approval["state"] = "pending"): Need => ({
  kind: "approval",
  key: "apr_one",
  at: 1,
  approval: { effect, state } as Approval,
});
const finding = (kind: string, state = "open") => ({ kind, state, evidence: ["apr_one"] }) as Insight;

describe("Today decisions", () => {
  it("checks an uncertain receipt before showing a fresh send, even after a newer task arrives", () => {
    const uncertain = { kind: "wait", wait: { key: "receipt:unknown" } } as Need;
    const stuck = { kind: "stuck", task: { overdue: true } } as Need;
    const rows = [
      { rank: priority(approval("write")), at: 1, name: "write" },
      { rank: priority(approval("send")), at: 3, name: "later send" },
      { rank: priority(approval("spend")), at: 2, name: "earlier payment" },
      { rank: priority(stuck), at: -20, name: "overdue" },
      { rank: priority(uncertain), at: -2, name: "check receipt" },
      { rank: priority(approval("send", "declined")), at: 0, name: "declined" },
    ];
    expect(rows.toSorted(byPriority).map((r) => r.name)).toEqual([
      "check receipt",
      "earlier payment",
      "later send",
      "write",
      "overdue",
      "declined",
    ]);
  });

  it("counts an expiry once and keeps interrupted work even with the same evidence", () => {
    const expiry = finding("approval_expiring");
    const other = finding("other");
    const review = finding("other", "review");
    const all = [expiry, other, review];
    expect(suggestionsFor(all, [approval("send")], new Set())).toEqual([other, review]);
    expect(suggestionsFor(all, [], new Set(["apr_one"]))).toEqual([review]);
    expect(suggestionsFor(all, [], new Set())).toEqual(all);
  });

  it("ignores restricted reads and retries only failed checks that are not already running", () => {
    const requests: string[] = [];
    const read = (name: string) => ({
      isEnabled: true,
      isSuccess: false,
      isError: true,
      isFetching: false,
      isStale: true,
      refetch: async () => requests.push(name),
    });
    const hidden = { ...read("private"), isEnabled: false };
    const pending = { ...read("pending"), isError: false, isFetching: true };
    const retrying = { ...read("running"), isFetching: true };
    const checks = checkHome([hidden, pending, retrying, read("failed")]);
    expect(checks.ready).toBe(false);
    expect(checks.failed).toBe(true);
    checks.retry();
    expect(requests).toEqual(["failed"]);
    expect(checkHome([hidden]).failed).toBe(false);
    expect(checkHome([pending]).ready).toBe(false);
  });
});
