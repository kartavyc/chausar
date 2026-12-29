import { ArrowDown, ArrowUp, ArrowUpDown, Table2 } from "lucide-react";
import { useMemo, useState } from "react";
import { locale, t } from "@/i18n";
import { Button, Dialog, SearchField, Select, count } from "@/kit";

type DataTable = { caption: string; columns: string[]; rows: string[][] };

// Read only the engine's rendered report. Template contents have no browsing
// context and are never attached. Only strings reach the app, never elements,
// attributes, links or instructions from the document.
function tables(html: string): DataTable[] {
  if (!html.includes("<table")) return [];
  const template = document.createElement("template");
  template.innerHTML = html;
  // Keep adjacent lines distinct, especially when two numbers share a cell.
  for (const line of template.content.querySelectorAll("br, p, div, li, pre, blockquote")) line.after("\n");
  return Array.from(template.content.querySelectorAll("table")).flatMap((table) => {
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
}

export function ReportTables({ html }: { html: string }) {
  const all = useMemo(() => tables(html), [html]);
  const [open, show] = useState(false);
  const [index, select] = useState(0);
  const table = all[index] ?? all[0];
  if (!table) return null;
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
            <Explore key={index} table={table} />
          </div>
        </Dialog>
      )}
    </>
  );
}

function Explore({ table }: { table: DataTable }) {
  const [query, search] = useState("");
  const [sort, order] = useState<{ column: number; desc: boolean }>();
  const fold = (v: string) => v.normalize("NFKC").toLowerCase();
  const term = fold(query.trim());
  const rows = table.rows.filter((row) => !term || row.some((cell) => fold(cell).includes(term)));
  if (sort) {
    const collator = new Intl.Collator(locale(), { numeric: true });
    rows.sort((a, b) => collator.compare(a[sort.column]!, b[sort.column]!) * (sort.desc ? -1 : 1));
  }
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
      </div>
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
