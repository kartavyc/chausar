import { ArrowDown, ArrowUp, ArrowUpDown, Table2 } from "lucide-react";
import { useMemo, useState } from "react";
import { t } from "@/i18n";
import { Button, Dialog, SearchField, Select, count } from "@/kit";
import { csv } from "@/kit/view/cells";
import { reportRows, type DataTable, type Sort } from "./report-rows";
import { chartWords, downloadReport } from "./report-reading";

// Read only the engine's rendered report. Template contents have no browsing
// context and are never attached. Only strings reach the app, never elements,
// attributes, links or instructions from the document.
function tables(html: string) {
  if (!html.includes("<table")) return { all: [], omitted: 0 };
  const template = document.createElement("template");
  template.innerHTML = html;
  for (const svg of template.content.querySelectorAll("svg")) svg.replaceWith(chartWords(svg));
  // Keep adjacent lines distinct, especially when two numbers share a cell.
  for (const line of template.content.querySelectorAll("br, p, div, li, pre, blockquote")) line.after("\n");
  const raw = Array.from(template.content.querySelectorAll("table"));
  const all = raw.flatMap((table) => {
    // A merged cell cannot be sorted independently of the rows it spans.
    if (table.querySelector("table, [colspan], [rowspan]") || table.parentElement?.closest("table"))
      return [];
    const [head, ...body] = Array.from(table.rows);
    if (
      !head ||
      !body.length ||
      !head.cells.length ||
      !Array.from(head.cells).every((c) => c.localName === "th")
    )
      return [];
    if (
      body.some((row) => row.cells.length !== head.cells.length || row.parentElement?.localName === "thead")
    )
      return [];
    const cells = (row: HTMLTableRowElement) => Array.from(row.cells, (cell) => cell.textContent.trim());
    return [
      { caption: table.caption?.textContent.trim() ?? "", columns: cells(head), rows: body.map(cells) },
    ];
  });
  return { all, omitted: raw.length - all.length };
}

export function ReportTables({
  html,
  title,
  version,
  allowDownload,
}: {
  html: string;
  title: string;
  version: number;
  allowDownload: boolean;
}) {
  const { all, omitted } = useMemo(() => tables(html), [html]);
  const [open, show] = useState(false);
  const [index, select] = useState(0);
  const table = all[index] ?? all[0];
  const note = omitted > 0 && (
    <p className="max-w-sm text-sm text-mute">
      {t("Tables left in the report · {n}. Sorting needs one header row and separate cells.", { n: omitted })}
    </p>
  );
  if (!table) return note;
  return (
    <>
      <Button icon={Table2} size="sm" onClick={() => show(true)}>
        {t("Explore tables")}
      </Button>
      {open && (
        <Dialog
          open
          width="lg"
          title={t("Explore tables")}
          onOpenChange={show}
          about={t(
            "Search and sort the report as written. This does not change it or look up workspace records.",
          )}
        >
          <div className="min-w-0 space-y-3">
            {note}
            {all.length > 1 && (
              <Select
                label={t("Report table")}
                value={String(index)}
                onChange={(v) => select(Number(v))}
                options={all.map((item, i) => ({
                  value: String(i),
                  label: item.caption || t("Table {n}", { n: i + 1 }),
                }))}
              />
            )}
            <Explore
              key={index}
              table={table}
              save={
                allowDownload
                  ? (rows) =>
                      downloadReport(title + " " + (index + 1), version, csv(table.columns, rows), "csv")
                  : undefined
              }
            />
          </div>
        </Dialog>
      )}
    </>
  );
}

function Explore({ table, save }: { table: DataTable; save?: (rows: string[][]) => void }) {
  const [query, search] = useState("");
  const [sort, order] = useState<Sort>();
  const rows = reportRows(table, query, sort);
  return (
    <>
      <div className="flex flex-wrap items-center gap-2">
        <SearchField
          className="min-w-36 flex-1"
          value={query}
          onChange={search}
          placeholder={t("Search this table")}
        />
        <span role="status" className="text-sm text-fg2">
          {t("{shown} of {total} rows", { shown: count(rows.length), total: count(table.rows.length) })}
        </span>
        {save && (
          <Button size="sm" disabled={!rows.length} onClick={() => save(rows)}>
            {t("Download shown rows as CSV")}
          </Button>
        )}
      </div>
      {save && <p className="text-sm text-fg2">{t("The CSV keeps the shown order and has no passcode.")}</p>}
      <div className="max-h-[45dvh] overflow-auto rounded-lg border border-line">
        <table
          className="w-full border-collapse text-left text-sm"
          aria-label={table.caption || t("Report table")}
        >
          <thead className="sticky top-0 bg-inner">
            <tr>
              {table.columns.map((title, column) => {
                const active = sort?.column === column;
                const Arrow = active ? (sort.desc ? ArrowDown : ArrowUp) : ArrowUpDown;
                return (
                  <th
                    key={column}
                    scope="col"
                    aria-sort={active ? (sort.desc ? "descending" : "ascending") : undefined}
                  >
                    <button
                      type="button"
                      className="flex w-full min-w-28 items-center justify-between gap-2 p-2 text-left font-medium wrap-anywhere hover:bg-hover"
                      onClick={() => order({ column, desc: active && !sort.desc })}
                    >
                      {title || t("Column {n}", { n: column + 1 })}
                      <Arrow size={14} className="shrink-0" aria-hidden />
                    </button>
                  </th>
                );
              })}
            </tr>
          </thead>
          <tbody>
            {rows.map((row, i) => (
              <tr key={i} className="border-t border-line align-top hover:bg-hover">
                {row.map((cell, j) => (
                  <td key={j} className="nums p-2 whitespace-pre-line wrap-anywhere">
                    {cell}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
        {!rows.length && <p className="p-3 text-sm text-mute">{t("No matching rows")}</p>}
      </div>
    </>
  );
}
