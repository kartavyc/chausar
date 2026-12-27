/**
 * Which messages the person has read. A yes is for exact words, so "read" is tied to the fingerprint
 * on screen when the message was opened: if the words change afterwards, it counts as unread again.
 */
import type { ApproveOne, MessageChecks, Prepared } from "@/contracts";

/** What job search's emails to employers are for, as outreach names it. */
export const APPROACH_PURPOSE = "job_application";

export type Reading = ReadonlyMap<string, string>;
type Shown = Pick<Prepared, "id" | "step" | "fingerprint">;

export const opened = (r: Reading, m: Shown): Reading => new Map(r).set(m.step, m.fingerprint);
export const isRead = (r: Reading, m: Shown) => r.get(m.step) === m.fingerprint;
/** It was opened, and says something else now. */
export const changed = (r: Reading, m: Shown) => r.has(m.step) && !isRead(r, m);

/** A permission the owner set that says no. Pressing Approve would be refused, so it is shown first. */
const FORBIDDEN = "permission_denies";

/** What keeps it from being approved: something about this person or these words, or a permission that forbids it. Time and limits only delay it. */
export const stoppers = (v: MessageChecks | null | undefined) =>
  (v?.blocks ?? []).filter((b) => b.kind === "person" || b.kind === "text" || b.code === FORBIDDEN);
/** What would hold it up when it is due. A wait that is over by then is not worth mentioning. */
export const delays = (v: MessageChecks | null | undefined, due?: number | null) =>
  (v?.blocks ?? []).filter(
    (b) =>
      (b.kind === "setup" && b.code !== FORBIDDEN) ||
      (b.kind === "wait" && !(due && b.until && b.until <= due)),
  );

/** The ones "approve what I have read" is about, each with the exact words it is a yes to. */
export function approvable(messages: Prepared[], r: Reading): ApproveOne[] {
  return messages
    .filter((m) => m.purpose !== APPROACH_PURPOSE && isRead(r, m) && stoppers(m.checks).length === 0)
    .map((m) => ({ id: m.id, step: m.step, fingerprint: m.fingerprint }));
}
