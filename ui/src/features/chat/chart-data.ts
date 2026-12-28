/** A small interchange format for agents that can only reply in text.
 * Numeric columns use internal keys. The label column keeps its heading for CSV output.
 * A malformed value invalidates the preview rather than becoming a zero.
 */
export const chartKinds = [
  "bar",
  "line",
  "area",
  "pie",
  "funnel",
  "gauge",
  "radar",
  "heatmap",
  "scatter",
  "candlestick",
  "gantt",
  "sankey",
] as const;
type Kind = (typeof chartKinds)[number];
export type ChartData = {
  kind: Kind;
  title: string;
  unit: string;
  header: string[];
  rows: string[][];
  stacked: boolean;
  horizontal: boolean;
};
export const isChartLanguage = (language: string) =>
  language === "chart" || chartKinds.some((kind) => language === kind);
export const chartSourceLimit = 48000;

function fields(line: string) {
  const cells: string[] = [];
  let cell = "",
    quoted = false,
    closed = false;
  for (let index = 0; index < line.length; index++) {
    const ch = line[index];
    if (quoted) {
      if (ch === '"' && line[index + 1] === '"') {
        cell += '"';
        index++;
      } else if (ch === '"') {
        quoted = false;
        closed = true;
      } else cell += ch;
    } else if (ch === ",") {
      cells.push(cell.trim());
      cell = "";
      closed = false;
    } else if (ch === '"' && !cell.trim() && !closed) {
      quoted = true;
      cell = "";
    } else if (ch === '"' || (closed && ch?.trim())) return null;
    else cell += ch;
    if (cell.length > 160 || cells.length >= 8) return null;
  }
  if (quoted) return null;
  cells.push(cell.trim());
  return cells;
}

export function numberCell(value: string): number | null {
  if (!/^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:e[+-]?\d+)?$/i.test(value)) return null;
  const n = Number(value);
  if (n === 0 && /[1-9]/.test(value.split(/e/i, 1)[0]!)) return null;
  return Number.isFinite(n) && Math.abs(n) <= Number.MAX_SAFE_INTEGER && (n === 0 || Math.abs(n) >= 1e-12)
    ? n
    : null;
}

function validDimensions(kind: Kind, n: number, count: number) {
  switch (kind) {
    case "gantt":
      return (n === 3 || n === 4) && count <= 60;
    case "sankey":
      return n === 3 && count <= 100;
    case "candlestick":
      return n === 5 && count <= 120;
    case "radar":
      return n >= 2 && n <= 6 && count >= 3 && count <= 12;
    case "scatter":
      return n === 2 || n === 3;
    case "gauge":
      return n === 2 && count === 1;
    case "pie":
    case "funnel":
      return n === 2 && count <= 24;
    case "heatmap":
      return n === 2;
    default:
      return n >= 2 && n <= 6;
  }
}

export function readChart(language: string, source: string): ChartData | null {
  if (!isChartLanguage(language) || source.length > chartSourceLimit) return null;
  const lines = chartLines(source);
  if (lines.length > 372) return null;
  const config = new Map<string, string>();
  while (lines.length) {
    const match = /^(type|title|unit|stacked|horizontal)\s*:\s*(.+)$/i.exec(lines[0]!);
    if (!match) break;
    const key = match[1]!.toLowerCase(),
      value = match[2]!.trim();
    if (config.has(key) || !value || value.length > 140) return null;
    config.set(key, value);
    lines.shift();
  }
  return readTable(language, config, lines);
}

function chartLines(source: string) {
  return source
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
}

/** The dashboard editor already has controls for the chart settings. */
export function readChartTable(
  kind: Kind,
  source: string,
  { title, unit, stacked, horizontal }: Pick<ChartData, "title" | "unit" | "stacked" | "horizontal">,
): ChartData | null {
  if (source.length > chartSourceLimit || unit.length > 140) return null;
  const config = new Map([
    ["title", title],
    ["unit", unit],
    ["stacked", String(stacked)],
    ["horizontal", String(horizontal)],
  ]);
  return readTable(kind, config, chartLines(source));
}

function readTable(language: string, config: Map<string, string>, lines: string[]): ChartData | null {
  const header = fields(lines.shift() ?? "");
  if (!header || !lines.length || lines.length > 366) return null;
  const rows: string[][] = [];
  for (const line of lines) {
    const cells = fields(line);
    if (!cells) return null;
    rows.push(cells);
  }
  return checkedChart(language, config, header, rows);
}

export function checkedChart(
  language: string,
  config: Map<string, string>,
  header: string[],
  rows: string[][],
): ChartData | null {
  const type = config.get("type")?.toLowerCase() ?? language;
  const kind = chartKinds.find((k) => k === type);
  if (!kind || (language !== "chart" && language !== kind)) return null;
  const flags = ["stacked", "horizontal"];
  if (flags.some((k) => config.has(k) && !["true", "false"].includes(config.get(k)!))) return null;
  const stacked = config.get("stacked") === "true",
    horizontal = config.get("horizontal") === "true";
  if (
    /^(?:n[0-9]+|__proto__|constructor|prototype)$/i.test(header[0] ?? "") ||
    header.some((h) => !h) ||
    new Set(header).size !== header.length ||
    !rows.length ||
    rows.length > 366 ||
    !validDimensions(kind, header.length, rows.length)
  )
    return null;
  if (
    (stacked && kind !== "bar" && kind !== "area") ||
    (horizontal && (kind !== "bar" || header.length !== 2 || stacked))
  )
    return null;
  for (const cells of rows) {
    if (cells.length !== header.length || !cells[0]) return null;
    const numbers =
      kind === "scatter" || kind === "gauge"
        ? cells.slice(0, 2)
        : kind === "gantt"
          ? []
          : kind === "sankey"
            ? cells.slice(2)
            : cells.slice(1);
    for (const raw of numbers) {
      const n = numberCell(raw);
      if (n === null || (n < 0 && (stacked || ["radar", "pie", "gauge", "funnel", "sankey"].includes(kind))))
        return null;
    }
    if (kind === "gauge" && Number(cells[1]) <= 0) return null;
  }
  return {
    kind,
    header,
    rows,
    title: config.get("title") ?? "",
    unit: config.get("unit") ?? "",
    horizontal,
    stacked,
  };
}

export function isNativeChart(chart: ChartData) {
  return !chart.stacked && !chart.horizontal && ["line", "bar", "area", "pie"].includes(chart.kind);
}

/** The basic charts share the same controls as a checked view.show response. */
export function nativeChart({ kind, rows, header }: ChartData) {
  const x = header[0]!;
  return {
    type: "chart",
    kind,
    x,
    series: header.slice(1).map((label, i) => ({ key: "n" + i, label })),
    data: rows.map(([label, ...cells]) => ({
      [x]: label,
      ...Object.fromEntries(cells.map((v, i) => ["n" + i, Number(v)])),
    })),
  };
}
