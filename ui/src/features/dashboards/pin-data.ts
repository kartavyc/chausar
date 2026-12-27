import { readView, type ViewSpec } from "@/kit/view";
import { checkedChart, isNativeChart, nativeChart, type ChartData } from "../chat/chart-data";

export type PinData = {
  view: Extract<ViewSpec, { type: "table" | "chart" }>;
  chart?: ChartData;
};

/** Compare only the cells the reader saw. A heading or unsupported sibling may have been
 * taken out of an older reply, so a matching position alone cannot identify the table. */
export function matchesCells(
  view: PinData["view"],
  original: PinData["view"],
  rows: number[],
  columns: number[],
) {
  if (view.type !== original.type) return false;
  const labels = view.type === "table" ? view.columns : view.series;
  const source = original.type === "table" ? original.columns : original.series;
  const values = view.type === "table" ? view.rows : view.data;
  const all = original.type === "table" ? original.rows : original.data;
  if (rows.length !== values.length || columns.length !== labels.length) return false;
  if (!columns.every((n, i) => labels[i]?.key === source[n]?.key && labels[i]?.label === source[n]?.label))
    return false;
  const keys = labels.map((c) => c.key);
  if (view.type === "chart") {
    if (original.type !== "chart" || view.kind !== original.kind || view.x !== original.x) return false;
    keys.push(view.x);
  }
  return rows.every((n, i) => {
    const after = values[i],
      before = all[n];
    return (
      !!before &&
      !!after &&
      keys.every(
        (key) =>
          Object.hasOwn(after, key) &&
          after[key] === (Object.hasOwn(before, key) ? (before[key] ?? null) : null),
      )
    );
  });
}

/** The engine returns text charts as named columns of plain text for static reports.
 * Only rebuild the matching checked plot. Never read commands or HTML from a cell. */
export function pinData(spec: unknown): PinData | null {
  const view = readView(spec);
  if (view?.type !== "table" && view?.type !== "chart") return null;
  const plot = (spec as { plot?: unknown }).plot;
  if (plot === undefined) return { view };
  if (view.type !== "table" || !plot || typeof plot !== "object") return null;
  const { kind, title, unit, stacked, horizontal } = plot as Record<string, unknown>;
  if (
    typeof kind !== "string" ||
    typeof title !== "string" ||
    title.length > 140 ||
    typeof unit !== "string" ||
    unit.length > 140 ||
    typeof stacked !== "boolean" ||
    typeof horizontal !== "boolean" ||
    view.rows.length > 366 ||
    view.columns.length > 6
  )
    return null;
  const config = new Map([
    ["type", kind],
    ["title", title],
    ["unit", unit],
    ["stacked", String(stacked)],
    ["horizontal", String(horizontal)],
  ]);
  const rows: string[][] = [];
  for (const row of view.rows) {
    const cells = view.columns.map((c) => row[c.key]);
    if (!cells.every((cell): cell is string => typeof cell === "string" && cell.length <= 160)) return null;
    rows.push(cells);
  }
  const chart = checkedChart(
    "chart",
    config,
    view.columns.map((c) => c.label),
    rows,
  );
  if (!chart) return null;
  if (!isNativeChart(chart)) return { view, chart };
  const native = readView(nativeChart(chart));
  return native?.type === "chart" ? { view: native, chart } : null;
}
