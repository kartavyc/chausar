import { ChartNoAxesColumn, Columns2, Download, Quote, Table2 } from "lucide-react";
import { type ReactNode, useMemo, useRef, useState } from "react";
import { t, tn } from "@/i18n";
import { Button } from "../button";
import { Chart } from "../chart";
import { money } from "../format";
import { SearchField, Segmented, Select } from "../field";
import { Table, type Sorting } from "../table";
import { csv, show } from "./cells";
import { Compare } from "./compare";
import type { DataRow as Row } from "./comparison";
import { isMoney, type View } from "./spec";

/** Indices always refer to the original visible data, independent of a local sort. */
export type ViewSlice = { view: Data; path: number[]; rows: number[]; series?: number; total: number };
export type Explore = {
  /** A reply heading drawn above a stack still counts as its first child in storage. */
  firstChild?: number;
  path?: number[];
  pin?: (slice: ViewSlice) => ReactNode;
  title?: string;
  unit?: string;
  expanded: boolean;
  quote?: (words: string) => void;
};
type Data = Extract<View, { type: "table" | "chart" }>;
type Shape = "bar" | "line" | "area";

function read(v: Data, unit?: string) {
  const chart = v.type === "chart";
  const fields = chart
    ? [
        { key: v.x, label: v.x, numeric: false },
        ...v.series.map((s) => ({
          key: s.key,
          label: unit ? s.label + " (" + unit + ")" : s.label,
          numeric: true,
        })),
      ]
    : v.columns;
  // Take only the named columns, in the order shown. Never expose extra fields of a record.
  const rows = (chart ? v.data : v.rows).map((point, i) => {
    const cells = fields.map(({ key }) => (Object.hasOwn(point, key) ? point[key] : null));
    return { id: String(i), cells, text: cells.map((x) => (typeof x === "number" ? String(x) : show(x))) };
  });
  return { fields, rows };
}

function sorted(rows: Row[], sort?: Sorting) {
  if (!sort) return rows;
  const col = Number(sort.id);
  const dir = sort.dir === "asc" ? 1 : -1;
  return rows.toSorted((a, b) => {
    const x = a.cells[col],
      y = b.cells[col];
    if (x == null || y == null) return Number(x == null) - Number(y == null);
    if (typeof x === "number" && typeof y === "number") return dir * (x - y);
    if (isMoney(x) && isMoney(y) && x.currency === y.currency) return dir * (x.minor - y.minor);
    return dir * (a.text[col] ?? "").localeCompare(b.text[col] ?? "", undefined, { numeric: true });
  });
}

function download(title: string, headers: string[], rows: Row[]) {
  const contents = csv(
    headers,
    rows.map((r) => r.cells),
  );
  const url = URL.createObjectURL(new Blob(["\uFEFF", contents], { type: "text/csv;charset=utf-8" }));
  const name =
    title
      .replace(/[^\p{L}\p{N} -]+/gu, " ")
      .trim()
      .slice(0, 80) || "Chausar";
  const a = document.createElement("a");
  a.download = name + ".csv";
  a.href = url;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 30_000);
}

/** Selection applies to this subset only. Never export or quote rows hidden by a new filter. */
export function DataView({ v, explore }: { v: Data; explore: Explore }) {
  const { unit, quote, expanded } = explore;
  const { rows, fields } = useMemo(() => read(v, unit), [v, unit]);
  const [mode, setMode] = useState<"chart" | "table">(v.type);
  // These choices change only the drawing. Keep row order, source, quotes and exports independent.
  const [shape, setShape] = useState<Shape>();
  const [focus, setFocus] = useState("all");
  const [search, filter] = useState("");
  const [selected, select] = useState(new Set<string>());
  const [comparison, compare] = useState<string>();
  const opener = useRef<HTMLButtonElement>(null);
  const [sort, setSort] = useState<Sorting>();
  const query = search.trim().toLowerCase();
  const visible = useMemo(
    () => (query ? rows.filter((r) => r.text.some((s) => s.toLowerCase().includes(query))) : rows),
    [rows, query],
  );
  const table = useMemo(() => sorted(visible, sort), [visible, sort]);
  const chosen = selected.size ? table.filter((r) => selected.has(r.id)) : table;
  const headers = fields.map((f) => f.label);
  const title = explore.title || (v.type === "chart" ? v.series.map((s) => s.label).join(", ") : t("Table"));
  const words =
    selected.size && quote
      ? [explore.title, headers.join(" | "), ...chosen.map((r) => r.text.join(" | "))]
          .filter(Boolean)
          .join("\n")
      : "";
  const chart = mode === "chart" && v.type === "chart";
  const adjustable = chart && v.kind !== "pie";
  const column = adjustable && focus !== "all" && v.series[Number(focus)] ? Number(focus) : undefined;
  const count = selected.size
    ? t("{n} selected", { n: chosen.length })
    : query
      ? t("{shown} of {total} rows", { shown: visible.length, total: rows.length })
      : tn(rows.length, "1 row", "{n} rows");

  // A replacement reply may reuse row indices. Never transfer priorities or quote a new
  // set of values in the middle of a comparison.
  const source = () => JSON.stringify([title, fields, chosen.map((r) => [r.id, r.cells])]);
  if (comparison !== undefined) {
    if (source() !== comparison) {
      compare(undefined);
      select(new Set());
    } else {
      return (
        <Compare
          title={title}
          headers={headers}
          rows={chosen}
          quote={quote}
          onBack={() => {
            compare(undefined);
            requestAnimationFrame(() => opener.current?.focus());
          }}
        />
      );
    }
  }
  if (!rows.length) return <p className="text-sm text-fg2">{t("This table has no data rows.")}</p>;

  return (
    <div className="min-w-0 space-y-3">
      <div className="flex flex-wrap items-center gap-2">
        {v.type === "chart" && (
          <Segmented<"chart" | "table">
            label={t("Display")}
            value={mode}
            onChange={setMode}
            options={[
              { value: "chart", icon: <ChartNoAxesColumn size={14} aria-hidden />, label: t("Chart") },
              { value: "table", icon: <Table2 size={14} aria-hidden />, label: t("Data") },
            ]}
          />
        )}
        {chart && v.kind !== "pie" && (
          <Select<Shape>
            quiet
            label={t("Chart style")}
            value={shape ?? v.kind}
            onChange={setShape}
            options={[
              { value: "bar", label: t("Bars") },
              { value: "line", label: t("Line") },
              { value: "area", label: t("Area chart") },
            ]}
          />
        )}
        <SearchField
          className="flex-1 basis-40"
          placeholder={t("Filter rows")}
          value={search}
          onChange={(s) => {
            filter(s);
            select(new Set());
          }}
        />
      </div>
      {adjustable && (v.series.length > 1 || (shape && shape !== v.kind)) && (
        <div className="flex flex-wrap items-center gap-1">
          {v.series.length > 1 && (
            <Select
              quiet
              className="max-w-full"
              label={t("Visible series")}
              value={focus}
              onChange={setFocus}
              options={[
                { value: "all", label: t("Compare series") },
                ...v.series.map((s, i) => ({
                  value: String(i),
                  label: v.series.some((other, j) => j !== i && other.label === s.label)
                    ? `${s.label} (${i + 1})`
                    : s.label,
                })),
              ]}
            />
          )}
          {(column !== undefined || (shape && shape !== v.kind)) && (
            <Button
              kind="ghost"
              size="sm"
              onClick={() => {
                setFocus("all");
                setShape(undefined);
              }}
            >
              {t("Original chart")}
            </Button>
          )}
          {column !== undefined && (
            <span className="text-sm text-mute">{t("Quotes and CSV keep every column.")}</span>
          )}
        </div>
      )}
      {!visible.length ? (
        <p className="py-4 text-sm text-fg2">{t("No matching rows")}</p>
      ) : chart ? (
        <Plot
          v={adjustable && shape ? { ...v, kind: shape } : v}
          column={column}
          title={title}
          rows={selected.size ? visible.filter((r) => selected.has(r.id)) : visible}
          expanded={expanded}
        />
      ) : (
        <Table<Row>
          label={title}
          rows={table}
          id={(r) => r.id}
          className={expanded ? "max-h-[50vh]" : "max-h-80"}
          selected={selected}
          onSelect={select}
          sort={sort}
          onSort={setSort}
          columns={fields.map((field, i) => ({
            id: String(i),
            title: field.label,
            width: fields.length === 3 ? "6.5rem" : fields.length > 3 ? "9.5rem" : "7rem",
            align: field.numeric || rows.some((r) => isMoney(r.cells[i])) ? "right" : "left",
            cell: (row) => <span title={row.text[i]}>{row.text[i]}</span>,
          }))}
        />
      )}
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1 border-t border-line pt-2 text-sm">
        <span role="status" className="nums text-fg2">
          {count}
        </span>
        {selected.size > 0 && (
          <Button kind="ghost" size="sm" onClick={() => select(new Set())}>
            {t("Clear selection")}
          </Button>
        )}
        {visible.length > 0 && (
          <div className="ml-auto flex flex-wrap items-center justify-end gap-1">
            {selected.size > 1 && chosen.length > 1 && (
              <Button
                ref={opener}
                size="sm"
                icon={Columns2}
                why={chosen.length > 6 && t("Select up to 6 rows to compare")}
                onClick={() => compare(source())}
              >
                {t("Compare selected")}
              </Button>
            )}
            {(selected.size > 0 || query || column !== undefined) &&
              chosen.length > 0 &&
              explore.pin?.({
                view: v,
                path: explore.path ?? [],
                rows: chosen.map((r) => Number(r.id)).sort((a, b) => a - b),
                series: column,
                total: rows.length,
              })}
            {quote && words && (
              <Button
                size="sm"
                icon={Quote}
                why={words.length > 4000 && t("Select up to 4,000 characters")}
                onClick={() => quote(words)}
              >
                {t("Quote rows in draft")}
              </Button>
            )}
            <Button size="sm" kind="ghost" icon={Download} onClick={() => download(title, headers, chosen)}>
              {selected.size ? t("Download selected CSV") : t("Download CSV")}
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}

function Plot({
  v,
  column,
  title,
  rows,
  expanded,
}: {
  v: Extract<Data, { type: "chart" }>;
  column?: number;
  title: string;
  rows: Row[];
  expanded: boolean;
}) {
  const limit = v.kind === "pie" ? 1 : 5;
  const columns = column === undefined ? v.series.slice(0, limit).map((_, i) => i) : [column];
  const amounts = rows.flatMap((r) => columns.map((i) => r.cells[i + 1])).filter((x) => x != null);
  const currency = amounts.find(isMoney)?.currency;
  if (currency && !amounts.every((x) => isMoney(x) && x.currency === currency)) {
    return <p>{t("These values use different units. Open Data to compare them.")}</p>;
  }
  const series = columns.map((i) => ({
    name: v.series[i]!.label,
    values: rows.map((r) => {
      const x = r.cells[i + 1];
      return isMoney(x) ? x.minor : typeof x === "number" && Number.isFinite(x) ? x : null;
    }),
  }));
  const values = series.flatMap((s) => s.values).filter((n) => n !== null);
  return (
    <>
      {column === undefined && v.series.length > limit && (
        <p className="text-sm text-fg2">
          {t("Chart shows the first {n} series. Data includes all series.", { n: limit })}
        </p>
      )}
      {values.length && values.every((x) => x === 0) ? (
        <p>{t("All recorded values are zero.")}</p>
      ) : v.kind === "pie" && values.some((x) => x < 0) ? (
        <p>{t("A pie chart cannot show negative values. Open Data to see the numbers.")}</p>
      ) : (
        <Chart
          label={column === undefined ? title : title + " · " + series[0]!.name}
          kind={v.kind}
          labels={rows.map((r) => r.text[0] ?? "")}
          series={series}
          height={expanded ? 320 : 200}
          format={currency ? (minor) => money({ minor, currency }) : undefined}
          tick={currency ? (minor) => money({ minor, currency }, { compact: true }) : undefined}
        />
      )}
    </>
  );
}
