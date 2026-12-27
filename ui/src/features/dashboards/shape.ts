/**
 * Turns what a widget's query returned into something to draw. Pure, so it is tested on its own.
 * Unknown shapes become a plain note rather than a broken chart.
 */
import type {
  MoneyGoal,
  Query,
  Filter,
  Insight,
  Money,
  Object as Record_,
  QueryResult,
  Receivables,
  Widget,
} from "@/contracts";
import { locale, t } from "@/i18n";
import { count, money } from "@/kit/format";
import type { Series } from "@/kit/chart";

export type ChartKind = "bar" | "line" | "area" | "pie" | "funnel";
export type Shaped =
  | { as: "stat"; value: string; sub?: string }
  | { as: "values"; rows: { label: string; value: string }[]; mixed: boolean; of?: number; shown: number }
  | {
      as: "chart";
      kind: ChartKind;
      labels: string[];
      series: Series[];
      currency?: string;
      /** Each label's filter values, for opening the records behind it. */
      keys: Record<string, unknown>[];
      /** How many groups there are, when fewer are shown. */
      of?: number;
    }
  | { as: "rows"; rows: Record_[]; total: number }
  | { as: "goal"; goal: MoneyGoal }
  | { as: "owed"; owed: Receivables }
  | { as: "insights"; list: Insight[] }
  | { as: "text"; text: string }
  | { as: "note"; text: string };

const CHARTS = ["bar", "line", "area", "pie", "funnel"];
const obj = (v: unknown): Record<string, unknown> | null =>
  v && typeof v === "object" && !Array.isArray(v) ? (v as Record<string, unknown>) : null;

export const isMoney = (v: unknown): v is Money => {
  const o = obj(v);
  return Boolean(
    o && Number.isSafeInteger(o.minor) && typeof o.currency === "string" && /^[A-Z]{3}$/.test(o.currency),
  );
};

type Figure = { n: number; currency?: string };
function amounts(v: unknown): Figure[] {
  if (typeof v === "number" && Number.isFinite(v) && Math.abs(v) <= Number.MAX_SAFE_INTEGER)
    return [{ n: v }];
  return (Array.isArray(v) ? v : [v]).filter(isMoney).map((m) => ({ n: m.minor, currency: m.currency }));
}
const show = (v: Figure) => (v.currency ? money({ minor: v.n, currency: v.currency }) : count(v.n));

/** The money reports return one figure per currency. Keep only amounts and
 * their labels, never the record IDs that support each figure. */
export function reportFigures(report: Record<string, unknown>) {
  const fields = [
    "billed",
    "credited",
    "received",
    "tds",
    "refunded",
    "earned",
    "expenses",
    "profit",
    "outstanding",
    "monthly",
    "yearly",
  ];
  return fields.flatMap((name) =>
    Object.entries(obj(report[name]) ?? {}).flatMap(([code, v]) =>
      isMoney(v) && v.currency === code ? [{ name, amount: v }] : [],
    ),
  );
}

/** A group's label: its values in order, with "Not set" for empty ones. */
export function groupLabel(key: Record<string, unknown>): string {
  const parts = Object.values(key).map((v) =>
    v === null || v === undefined || v === ""
      ? t("Not set")
      : isMoney(v)
        ? money(v)
        : (dated(String(v)) ?? t(String(v))),
  );
  return parts.join(", ") || t("All");
}

/** A month or a day, as the engine groups them, the way a person writes it: "Dec 2026", "16 Dec 2026". */
function dated(v: string): string | null {
  const m = /^\d{4}-(0[1-9]|1[0-2])(-(0[1-9]|[12]\d|3[01]))?$/.exec(v);
  if (!m) return null;
  return new Intl.DateTimeFormat(locale(), {
    ...(m[2] && { day: "numeric" }),
    month: "short",
    year: "numeric",
    timeZone: "UTC",
  }).format(Date.parse(m[2] ? v : `${v}-01`));
}

/** Keep the board, presentation and question context on the same units and totals. */
export function shapeWidget(widget: Widget, data: unknown): Shaped {
  const op = obj(widget.query)?.op;
  return shape(widget.kind, data, widget.options, typeof op === "string" ? op : undefined);
}

export function shape(
  kind: string,
  data: unknown,
  options: Record<string, unknown> = {},
  op?: string,
): Shaped {
  const o = obj(data);
  if (kind === "text") return { as: "text", text: typeof options.text === "string" ? options.text : "" };
  if (o && typeof o.error === "string") return { as: "note", text: o.error };
  if (op === "money.goal" && o) return { as: "goal", goal: o as unknown as MoneyGoal };
  if (op === "money.receivables" && o) return { as: "owed", owed: o as unknown as Receivables };
  if (op === "insights.list" && Array.isArray(data)) return { as: "insights", list: data as Insight[] };
  if (o && ("groups" in o || "rows" in o || typeof o.total === "number"))
    return fromQuery(kind, o as unknown as QueryResult, op);
  if (o && kind === "stat") {
    const figures = reportFigures(o);
    if (figures.length === 1)
      return { as: "stat", value: money(figures[0]!.amount), sub: words(figures[0]!.name) };
    if (figures.length)
      return {
        as: "values",
        mixed: new Set(figures.map((f) => f.amount.currency)).size > 1,
        shown: figures.length,
        rows: figures.map((f) => ({
          label: t(words(f.name)),
          value: money(f.amount) + " " + f.amount.currency,
        })),
      };
  }
  return { as: "note", text: t("This widget has nothing to show in this form.") };
}

function fromQuery(kind: string, q: QueryResult, op?: string): Shaped {
  // Grouping runs by their outcome or turns by model must not turn the first
  // group into a total, or plot the cost in the same units as the tokens.
  const primary =
    op === "dashboards.agent_work" || op === "dashboards.workflow_health"
      ? "runs"
      : op === "dashboards.ai_usage"
        ? "tokens"
        : op === "dashboards.margins"
          ? "profit"
          : undefined;
  if (kind === "stat" && (primary === "runs" || primary === "tokens")) {
    return { as: "stat", value: count(q.total) };
  }
  const groups = q.groups ?? null;
  if (!groups) {
    if (kind === "stat") return { as: "stat", value: count(q.total) };
    return { as: "rows", rows: q.rows ?? [], total: q.total };
  }
  if (!groups.length) return { as: "note", text: t("No recorded value") };
  const names = primary ? [primary] : [...new Set(groups.flatMap((g) => Object.keys(g.measures)))];
  const metrics = names.length ? names : ["count"];
  const cells = groups.map((g) => metrics.map((m) => amounts(names.length ? g.measures[m] : g.count)));
  const known = cells.flat(2);
  if (!known.length) return { as: "note", text: t("No recorded value") };
  const currency = known[0]!.currency;
  const mixed =
    known.some((v) => v.currency !== currency) || cells.some((row) => row.some((v) => v.length > 1));
  const of = q.groups_total && q.groups_total > groups.length ? q.groups_total : undefined;
  if (kind === "stat" && groups.length === 1 && metrics.length === 1 && !mixed && !of) {
    return { as: "stat", value: show(known[0]!) };
  }
  if (
    mixed ||
    kind === "stat" ||
    metrics.length > 5 ||
    (["pie", "funnel"].includes(kind) &&
      (metrics.length > 1 || known.some((v) => v.n < 0) || known.length < groups.length))
  ) {
    const rows = groups.flatMap((g, i) =>
      metrics.map((m, j) => ({
        label: [groupLabel(g.key), words(m)].join(" · "),
        value:
          cells[i]![j]!.map((v) => show(v) + (v.currency ? " " + v.currency : "")).join(" · ") ||
          t("No recorded value"),
      })),
    );
    return { as: "values", rows, mixed, of, shown: groups.length };
  }
  const series: Series[] = metrics.map((m, j) => ({
    name: words(m),
    values: cells.map((row) => row[j]?.[0]?.n ?? null),
  }));
  return {
    as: "chart",
    kind: (CHARTS.includes(kind) ? kind : "bar") as ChartKind,
    labels: groups.map((g) => groupLabel(g.key)),
    series,
    currency,
    keys: groups.map((g) => g.key),
    of,
  };
}

/** `spent_total` reads as "Spent total". */
export const words = (key: string) => {
  const s = key.replace(/_/g, " ").trim();
  return s.charAt(0).toUpperCase() + s.slice(1);
};

/** The query behind one bar: the widget's own filters plus the group's values. */
export function drill(query: unknown, key: Record<string, unknown>): Query | null {
  const q = obj(query);
  if (!q || typeof q.type !== "string") return null;
  const by = Array.isArray(q.group_by) ? (q.group_by as { field: string; bucket?: string | null }[]) : [];
  const where = Array.isArray(q.where) ? [...(q.where as Filter[])] : [];
  for (const [field, value] of Object.entries(key)) {
    const bucket = by.find((g) => g.field === field)?.bucket;
    if (value === null || value === undefined) where.push({ field, op: "empty" });
    else if (!bucket) where.push({ field, op: "eq", value });
    else {
      const range = span(String(value), bucket);
      if (!range) return null;
      where.push({ field, op: "gte", value: range[0] }, { field, op: "lt", value: range[1] });
    }
  }
  return {
    type: q.type,
    where,
    ...(typeof q.search === "string" ? { search: q.search } : {}),
    ...(q.include_archived === true && { include_archived: true }),
  };
}

/** `2026-01` by month is 1 January up to 1 February. Weeks start on Monday in the workspace calendar. */
export function span(v: string, bucket: string): [string, string] | null {
  const m = /^(\d{4})(?:-(\d{2}))?/.exec(v);
  if (!m) return null;
  const y = Number(m[1]);
  if (bucket === "year") return [`${y}-01-01`, `${y + 1}-01-01`];
  if (bucket === "month" && m[2]) {
    const n = Number(m[2]);
    const next = n === 12 ? `${y + 1}-01` : `${y}-${String(n + 1).padStart(2, "0")}`;
    return [`${y}-${m[2]}-01`, `${next}-01`];
  }
  const quarter = /^(\d{4})-Q([1-4])$/.exec(v);
  if (bucket === "quarter" && quarter) {
    const q = Number(quarter[2]);
    const start = (n: number) => String((n - 1) * 3 + 1).padStart(2, "0");
    return [y + "-" + start(q) + "-01", q === 4 ? y + 1 + "-01-01" : y + "-" + start(q + 1) + "-01"];
  }
  if ((bucket === "day" || bucket === "week") && /^\d{4}-\d{2}-\d{2}$/.test(v)) {
    const d = new Date(`${v}T00:00:00Z`);
    if (!Number.isFinite(d.getTime()) || d.toISOString().slice(0, 10) !== v) return null;
    d.setUTCDate(d.getUTCDate() + (bucket === "week" ? 7 : 1));
    return [v, d.toISOString().slice(0, 10)];
  }
  return null;
}
