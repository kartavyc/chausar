import { ArrowDown, ArrowUp, ArrowUpDown, ChevronLeft, ChevronRight } from "lucide-react";
import { useDeferredValue, useEffect, useMemo, useState } from "react";
import type { Cell, Preview, Row, SheetInfo, TableOut } from "@/contracts";
import { useCall, useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, IconButton, Input, SearchField, Select, Waiting } from "@/kit";
import { useMay } from "@/shell/role";

// documents.table can send either a small sample or the entire sheet. Check its
// dimensions before asking for the latter, then draw one page at a time.
const MAX_FILE = 25 * 1024 * 1024;
const MAX_ALL = 4 * 1024 * 1024;
const MAX_CELLS = 75000;
const PAGE = 25;
const MAX_COLUMNS = 200;

export function TablePreview({ p, savedRevision = false }: { p: Preview; savedRevision?: boolean }) {
  const may = useMay("documents.table");
  const available = useHas("documents.table");
  if (savedRevision) return <Basic p={p} />;
  if (!p.file.size) return <p className="text-fg2">{t("This file is empty.")}</p>;
  if (!may || !available || p.file.size > MAX_FILE) return <Basic p={p} />;
  return <Workbook key={p.file.sha256} p={p} />;
}

type Read = { table?: TableOut; failed?: boolean; partial?: boolean };
function Workbook({ p }: { p: Preview }) {
  const { id, size, sha256, name } = p.file;
  const excel = /\.xlsx?$/i.test(name);
  const call = useCall();
  const [sheet, pick] = useState<string>();
  const [sheets, setSheets] = useState<SheetInfo[]>([]);
  const [attempt, retry] = useState(0);
  const [typed, type] = useState("");
  const [read, setRead] = useState<Read>({});
  function choose(name?: string) {
    setRead({});
    pick(name);
    retry((n) => n + 1);
  }
  useEffect(() => {
    const ctl = new AbortController();
    const request = (all: boolean) => call("documents.table", { file_id: id, sheet, all }, ctl.signal);
    async function load() {
      const meta = await request(false);
      if (ctl.signal.aborted) return;
      if (meta.sha256 !== sha256 || (excel && meta.format !== "xlsx" && meta.format !== "xls")) {
        setRead({ failed: true });
        return;
      }
      setSheets(meta.sheets);
      if (meta.rows <= meta.sample.length) {
        setRead({ table: meta });
        return;
      }
      if (size <= MAX_ALL && meta.rows * meta.columns.length <= MAX_CELLS) {
        try {
          const full = await request(true);
          if (ctl.signal.aborted) return;
          if (full.sha256 !== sha256) {
            setRead({ failed: true });
            return;
          }
          if (full.all && full.all.length === full.rows) {
            setRead({ table: full });
            return;
          }
        } catch {
          if (ctl.signal.aborted) return;
        }
      }
      setRead({ table: meta, partial: true });
    }
    void load().catch(() => {
      if (!ctl.signal.aborted) setRead({ failed: true });
    });
    return () => ctl.abort();
  }, [call, id, sha256, size, excel, sheet, attempt]);
  const table = read.table;
  const active = table?.sheet ?? sheet ?? sheets[0]?.name;
  return (
    <div className="flex min-w-0 flex-col gap-3">
      {!!sheets.length && (
        <div className="flex min-w-0 items-center gap-2">
          <span className="text-sm text-fg2">{t("Sheet")}</span>
          <Select
            label={t("Sheet")}
            className="flex-1"
            value={active}
            onChange={choose}
            options={sheets.map((s) => ({ value: s.name, label: s.name }))}
          />
        </div>
      )}
      {read.failed ? (
        <div className="flex flex-col gap-3">
          <p role="status" className="text-sm text-fg2">
            {excel ? t("This sheet is empty or could not be read.") : t("The table could not be read.")}
          </p>
          {excel && !sheets.length && (
            <div className="flex min-w-0 items-center gap-2">
              <Input
                value={typed}
                onChange={(e) => type(e.target.value)}
                aria-label={t("Sheet name")}
                placeholder={t("Sheet name")}
              />
              <Button size="sm" disabled={!typed.trim()} onClick={() => choose(typed.trim())}>
                {t("Open sheet")}
              </Button>
            </div>
          )}
          <Button size="sm" className="self-start" onClick={() => choose(sheet)}>
            {t("Try again")}
          </Button>
          {!sheet && <Basic p={p} />}
        </div>
      ) : !table ? (
        <Waiting />
      ) : (
        <>
          {table.above.length > 0 && <Notes title={t("Above the table")} lines={table.above} />}
          {table.formulas > 0 && (
            <p className="text-sm text-fg2">
              {t("Formula cells show the values saved in the workbook. Formulas are never run.")}
            </p>
          )}
          {read.partial && (
            <p role="status" className="text-sm text-fg2">
              {t("Only a sample could be loaded. Search and sorting apply to the rows shown.")}
            </p>
          )}
          <Grid key={active} columns={table.columns} rows={table.all ?? table.sample} total={table.rows} />
          {table.below.length > 0 && <Notes title={t("Below the table")} lines={table.below} />}
        </>
      )}
    </div>
  );
}
function Notes({ title, lines }: { title: string; lines: string[] }) {
  return (
    <details className="text-sm text-fg2">
      <summary className="cursor-pointer">{title}</summary>
      <pre className="mt-1 max-h-36 overflow-auto whitespace-pre-wrap break-words font-sans">
        {lines.join("\n")}
      </pre>
    </details>
  );
}

/** Preserve the existing preview on engines without the structured reader,
 * without mounting an unbounded spreadsheet. Never pass cell text to Markdown. */
function Basic({ p }: { p: Preview }) {
  const rows = p.rows ?? [];
  if (!rows.length)
    return (
      <p className="text-sm text-fg2">{t("No rows to show. Download the file to check the original.")}</p>
    );
  const width = Math.min(MAX_COLUMNS, Math.max(...rows.map((r) => r.length)));
  const columns = Array.from({ length: width }, (_, i) => t("Column {n}", { n: i + 1 }));
  return (
    <div className="flex flex-col gap-2">
      <p className="text-sm text-fg2">
        {t("Only the preview is available. Download the file to see the original.")}
      </p>
      <Grid
        columns={columns}
        rows={rows.map((line, i) => ({ n: i + 1, cells: line.slice(0, width).map((v) => ({ v })) }))}
        total={rows.length}
      />
    </div>
  );
}

type Sort = { index: number; direction: "ascending" | "descending" };
function Grid({ columns, rows, total }: { columns: string[]; rows: Row[]; total: number }) {
  const [query, search] = useState("");
  const find = useDeferredValue(query.trim().toLocaleLowerCase());
  const [page, setPage] = useState(0);
  const [sort, setSort] = useState<Sort>();
  const matches = useMemo(() => {
    const result = find
      ? rows.filter((r) => r.cells.some((c) => c.v.toLocaleLowerCase().includes(find)))
      : rows;
    if (!sort) return result;
    const compare = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });
    const { index, direction } = sort;
    const numeric = result.every((r) => {
      const value = r.cells[index]?.v.trim();
      return !value || Number.isFinite(Number(value));
    });
    return [...result].sort((a, b) => {
      const x = a.cells[index]?.v ?? "";
      const y = b.cells[index]?.v ?? "";
      if (!x || !y) return Number(!x) - Number(!y);
      return (direction === "ascending" ? 1 : -1) * (numeric ? Number(x) - Number(y) : compare.compare(x, y));
    });
  }, [rows, find, sort]);
  const first = page * PAGE;
  function order(index: number) {
    setPage(0);
    setSort(
      sort?.index !== index
        ? { index, direction: "ascending" }
        : sort.direction === "ascending"
          ? { index, direction: "descending" }
          : undefined,
    );
  }
  return (
    <>
      <SearchField
        value={query}
        onChange={(v) => {
          search(v);
          setPage(0);
        }}
        placeholder={t("Search rows")}
      />
      <div className="flex items-center gap-1 text-sm text-fg2">
        <span role="status" className="flex-1">
          {!total
            ? t("No rows below the header.")
            : !matches.length
              ? t("No matching rows.")
              : t("{first}–{last} of {rows} rows", {
                  first: first + 1,
                  last: Math.min(first + PAGE, matches.length),
                  rows: matches.length,
                })}
        </span>
        {rows.length < total && <span>{t("{n} rows in total", { n: total })}</span>}
        {matches.length > PAGE && (
          <>
            <IconButton
              size="sm"
              icon={ChevronLeft}
              disabled={!page}
              label={t("Previous rows")}
              onClick={() => setPage(page - 1)}
            />
            <IconButton
              size="sm"
              icon={ChevronRight}
              disabled={first + PAGE >= matches.length}
              label={t("Next rows")}
              onClick={() => setPage(page + 1)}
            />
          </>
        )}
      </div>
      <div
        className="max-h-[55vh] min-w-0 overflow-auto rounded-md border border-line"
        tabIndex={0}
        role="region"
        aria-label={t("Table preview")}
      >
        <table className="nums w-full text-left text-sm">
          <thead className="sticky top-0 z-10 bg-bg">
            <tr>
              <th className="px-2 text-xs font-normal text-mute" scope="col">
                #
              </th>
              {columns.map((label, i) => {
                const direction = sort?.index === i ? sort.direction : undefined;
                const Icon =
                  direction === "ascending" ? ArrowUp : direction === "descending" ? ArrowDown : ArrowUpDown;
                return (
                  <th scope="col" key={i} aria-sort={direction}>
                    <button
                      type="button"
                      onClick={() => order(i)}
                      className="flex w-full items-center gap-2 px-2 py-2 text-left font-medium hover:bg-hover"
                    >
                      <span className="max-w-56 truncate" title={label}>
                        {label}
                      </span>
                      <Icon aria-hidden size={13} className="shrink-0 text-mute" />
                    </button>
                  </th>
                );
              })}
            </tr>
          </thead>
          <tbody>
            {matches.slice(first, first + PAGE).map((r) => (
              <tr key={r.n} className="border-t border-line align-top hover:bg-hover">
                <th scope="row" className="px-2 py-1.5 text-xs font-normal text-mute">
                  {r.n}
                </th>
                {columns.map((_, i) => (
                  <td key={i} className="px-2 py-1.5">
                    <Value cell={r.cells[i]} />
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}
function Value({ cell }: { cell?: Cell }) {
  if (!cell) return null;
  return (
    <div className="max-h-32 w-max max-w-64 overflow-auto whitespace-pre-wrap break-words">
      {cell.v}
      {cell.formula && (
        <span className="ml-1 text-xs font-medium text-accent-text" title={t("Saved formula result")}>
          ƒx
        </span>
      )}
    </div>
  );
}
