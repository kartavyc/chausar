import type { Figure, Object as Obj, Receivables, Summary } from "@/contracts";
import { amountOf } from "./parts";

type Figures = Summary["received"];

// Work from the report's source ids, never the first page of a record list.
export function less(positive: Figures, negative: Figures): Figures {
  const result: Figures = {};
  for (const currency of new Set([...Object.keys(positive), ...Object.keys(negative)])) {
    const plus = positive[currency];
    const minus = negative[currency];
    result[currency] = {
      currency,
      minor: (plus?.minor ?? 0) - (minus?.minor ?? 0),
      ids: [...(plus?.ids ?? []), ...(minus?.ids ?? [])],
    };
  }
  return result;
}

export function overdue(report: Receivables): Figures {
  const result: Figures = {};
  for (const [currency, groups] of Object.entries(report.buckets)) {
    const late = groups.filter((g) => g.name !== "not_due" && g.ids.length);
    if (late.length)
      result[currency] = {
        currency,
        minor: late.reduce((n, g) => n + g.minor, 0),
        ids: late.flatMap((g) => g.ids),
      };
  }
  return result;
}

export type Basis = "cash" | "billed" | "balance" | "profit" | "taxable" | "tds" | "amount";

// The contribution is frequently different from the face value on the document.
export function contribution(o: Obj, basis?: Basis) {
  if (!basis) return amountOf(o, "total") ?? amountOf(o, "amount");
  const key =
    basis === "cash" || o.type === "expense"
      ? "amount"
      : basis === "billed" || basis === "profit"
        ? "taxable"
        : basis;
  const value = amountOf(o, key);
  const subtract =
    (basis === "cash" && o.type === "refund") ||
    ((basis === "billed" || basis === "profit") && o.type === "credit_note") ||
    (basis === "profit" && o.type === "expense");
  return value && subtract ? { ...value, minor: -value.minor } : value;
}

export function hasActivity(s: Summary) {
  return [s.received, s.refunded, s.billed, s.credited, s.earned, s.expenses, s.outstanding].some(
    (figures) => Object.keys(figures).length > 0,
  );
}

export function bucketFigures(report: Receivables, name: string): Figure[] {
  return Object.entries(report.buckets).flatMap(([currency, groups]) =>
    groups.filter((g) => g.name === name && g.ids.length).map((g) => ({ ...g, currency })),
  );
}
