import type { Figure } from "@/contracts";
import { money } from "@/kit/format";

type Figures = Record<string, Figure>;

/** Each amount is already calculated by the engine in its own currency. */
export const amounts = (figures: Figures) =>
  Object.values(figures)
    .filter((f) => f.minor !== 0)
    .map((f) => money(f))
    .join(", ");

export const idsOf = (figures: Figures) => Object.values(figures).flatMap((f) => f.ids);

// Avoid repeating the same payments in two periods. Equal totals alone
// cannot tell us whether they came from the same set of records.
export function samePayments(today: Figures, since: Figures) {
  if (Object.keys(today).length !== Object.keys(since).length) return false;
  return Object.entries(today).every(([currency, f]) => {
    const other = since[currency];
    if (!other || other.currency !== f.currency || other.minor !== f.minor || !f.ids.length) return false;
    const ids = new Set(other.ids);
    return ids.size === f.ids.length && f.ids.every((id) => ids.delete(id));
  });
}
