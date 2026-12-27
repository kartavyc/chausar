import { t } from "@/i18n";
import { count, money } from "@/kit/format";
import { groupLabel, isMoney, words, reportFigures } from "./shape";

/** One figure with a stable identity. Never compare by row position or display text. */
export type Reading = {
  key: string;
  label: string;
  value: number;
  measure: string;
  currency?: string;
  group?: Record<string, unknown>;
};

export function readingKey(measure: string, group?: Record<string, unknown>, currency?: string) {
  return JSON.stringify([
    measure,
    group
      ? Object.keys(group)
          .sort()
          .map((k) => [k, group[k]])
      : null,
    currency,
  ]);
}

export function readingText({ value, currency }: Pick<Reading, "value" | "currency">) {
  return currency ? money({ minor: value, currency }) : count(value);
}

function object(v: unknown) {
  return v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : undefined;
}

/** Top-level totals may be counts, a single amount or a map of one figure per currency.
 * Grouped measures may be one amount or a list by currency. Empty never means zero.
 * If two groups have the same identity, neither can safely be tracked over time. */
export function readings(data: unknown): Reading[] {
  const root = object(data);
  if (!root || root.error != null) return [];
  const unique = new Map<string, Reading | null>();
  function add(measure: string, raw: unknown, group?: Record<string, unknown>) {
    const values = Array.isArray(raw) ? raw : [raw];
    for (const v of values) {
      const value = isMoney(v) ? v.minor : v;
      if (typeof value !== "number" || !Number.isFinite(value) || Math.abs(value) > Number.MAX_SAFE_INTEGER)
        continue;
      const currency = isMoney(v) ? v.currency : undefined;
      const key = readingKey(measure, group, currency);
      const label = [
        group && Object.keys(group).length > 0 && groupLabel(group),
        measure === "total" && !group && !currency ? t("Total") : t(words(measure)),
        currency,
      ]
        .filter(Boolean)
        .join(" · ");
      unique.set(key, unique.has(key) ? null : { key, label, value, measure, group, currency });
    }
  }
  for (const f of reportFigures(root)) add(f.name, f.amount);
  const totals = object(root.total);
  if (totals && !isMoney(root.total)) {
    for (const [code, v] of Object.entries(totals)) if (isMoney(v) && code === v.currency) add("total", v);
  } else add("total", root.total);
  for (const name of ["paid", "owed"]) if (isMoney(root[name])) add(name, root[name]);
  if (Array.isArray(root.groups)) {
    for (const g of root.groups) {
      const row = object(g);
      const group = object(row?.key);
      if (!row || !group) continue;
      const entries = Object.entries(object(row.measures) ?? {});
      if (!entries.length) add("count", row.count, group);
      for (const [name, v] of entries) add(name, v, group);
    }
  }
  return [...unique.values()].filter((x): x is Reading => !!x);
}
