import { t, tn } from "@/i18n";
import { isMoney } from "./spec";

export type DataRow = { id: string; cells: unknown[]; text: string[] };
export type Priority = { prefer: "lower" | "higher"; points: number };
export type Priorities = Record<number, Priority | undefined>;
export const pointsLabel = (n: number) => tn(n, "1 point", "{n} points");
export const preferenceLabel = (p: Priority["prefer"]) => (p === "lower" ? t("Lower") : t("Higher"));

const missing = (x: unknown) => x == null || (typeof x === "string" && !x.trim());
const display = (r: DataRow, i: number) => (missing(r.cells[i]) ? t("Unknown") : r.text[i]!);

// Only compare complete measurements of the same kind. Numeric-looking text might be an ID,
// a date or a range. A currency is part of the unit, even if the amounts happen to match.
function measurements(cells: unknown[]) {
  const first = cells[0];
  if (isMoney(first) && cells.every(isMoney) && cells.every((x) => x.currency === first.currency)) {
    return cells.map((x) => x.minor);
  }
  if (cells.every((x) => typeof x === "number") && cells.every((x) => Math.abs(x) <= Number.MAX_SAFE_INTEGER))
    return cells;
}

export function compareRows(headers: string[], rows: DataRow[], priorities: Priorities) {
  const scores = rows.map(() => 0);
  const named =
    headers.length > 1 &&
    rows.every((r) => typeof r.cells[0] === "string" && r.cells[0].trim() && r.cells[0].length <= 64) &&
    new Set(rows.map((r) => r.text[0]!.trim())).size === rows.length;
  const names = rows.map((r) => {
    const source = t("Row {n}", { n: Number(r.id) + 1 });
    return { source, label: named ? r.text[0]! : source };
  });
  let total = 0;
  const fields = headers.map((header, i) => {
    const label = !header.trim()
      ? t("Column {n}", { n: i + 1 })
      : headers.indexOf(header) === headers.lastIndexOf(header)
        ? header
        : `${header} (${i + 1})`;
    const cells = rows.map((r) => r.cells[i]);
    const mixed = new Set(cells.filter(isMoney).map((x) => x.currency)).size > 1;
    const values = rows.map((r) => {
      const x = r.cells[i];
      return mixed && isMoney(x) ? display(r, i) + " (" + x.currency + ")" : display(r, i);
    });
    const numbers = measurements(cells);
    const different =
      new Set(
        cells.map((x, j) => {
          if (missing(x)) return null;
          if (isMoney(x)) return `${x.currency} ${x.minor}`;
          return `${typeof x} ${values[j]}`;
        }),
      ).size > 1;
    const numeric = Boolean(numbers && different);
    const reason = mixed
      ? t("Different currencies")
      : !numbers && cells.some((x) => isMoney(x) || typeof x === "number")
        ? cells.some(missing)
          ? t("Value missing")
          : t("Mixed values")
        : undefined;
    const rule = priorities[i];
    const priority =
      numeric && rule && Number.isInteger(rule.points) && rule.points >= 1 && rule.points <= 5
        ? rule
        : undefined;
    const awards = rows.map(() => 0);
    if (numbers && priority) {
      const best = priority.prefer === "lower" ? Math.min(...numbers) : Math.max(...numbers);
      total += priority.points;
      numbers.forEach((x, j) => {
        if (x !== best) return;
        awards[j] = priority.points;
        scores[j] = scores[j]! + priority.points;
      });
    }
    return { i, label, values, different, numeric, reason, priority, awards };
  });
  const highest = Math.max(...scores);
  const leaders = names.filter((_, j) => total && scores[j] === highest).map((n) => n.label);
  const result =
    leaders.length > 1 && leaders.length === names.length
      ? t("All options tied")
      : leaders.length > 1
        ? t("Tied for the lead · {names}", { names: leaders.join(", ") })
        : leaders.length
          ? t("Most points · {name}", { name: leaders[0]! })
          : "";
  return { fields, names, named, scores, total, result };
}

export function comparisonQuote(
  title: string,
  comparison: ReturnType<typeof compareRows>,
  differences: boolean,
) {
  const { fields, names, named, scores, total, result } = comparison;
  const visible = fields.filter((f) => !differences || f.different || (named && !f.i));
  const line = (cells: string[]) => cells.map((x) => x.replace(/[\r\n\u2028\u2029]+/g, " ")).join(" | ");
  return [
    line([title, t("Comparison"), ...(differences ? [t("Differences only")] : [])]),
    ...visible.flatMap(({ label, priority }) =>
      priority ? [line([label, preferenceLabel(priority.prefer), pointsLabel(priority.points)])] : [],
    ),
    line([t("Source row"), ...visible.map((f) => f.label), ...(total ? [t("Points")] : [])]),
    ...names.map((n, j) =>
      line([n.source, ...visible.map((f) => f.values[j]!), ...(total ? [`${scores[j]}/${total}`] : [])]),
    ),
    line([result]),
  ]
    .filter(Boolean)
    .join("\n");
}
