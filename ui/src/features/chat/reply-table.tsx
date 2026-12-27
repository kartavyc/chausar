import { Columns2, Download, Quote, RefreshCw } from "lucide-react";
import { use, useMemo, useRef, useState } from "react";
import { t, tn } from "@/i18n";
import { Button, Input, SearchField, Select, Table, type Sorting } from "@/kit";
import { csv, show } from "@/kit/view/cells";
import { Compare } from "@/kit/view/compare";
import { isMoney } from "@/kit/view/spec";
import { AddQuote } from "./quote-context";
import {
  MAX_QUOTE_CHARS,
  type ReplyCell,
  type ReplyTableSpec,
  formatReplyTableQuote,
  tableFilterValues,
} from "./reply-blocks";

type Row = { id: string; cells: ReplyCell[]; text: string[] };

function sortedRows(rows: Row[], sort?: Sorting) {
  if (!sort) return rows;
  const col = Number(sort.id);
  const dir = sort.dir === "asc" ? 1 : -1;
  return rows.toSorted((a, b) => {
    const x = a.cells[col];
    const y = b.cells[col];
    if (x == null || y == null) return Number(x == null) - Number(y == null);
    if (typeof x === "number" && typeof y === "number") return dir * (x - y);
    if (isMoney(x) && isMoney(y) && x.currency === y.currency) return dir * (x.minor - y.minor);
    return dir * (a.text[col] ?? "").localeCompare(b.text[col] ?? "", undefined, { numeric: true });
  });
}

function downloadCsv(title: string, headers: string[], rows: Row[]) {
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

export default function ReplyTable({ spec, source }: { spec: ReplyTableSpec; source: string }) {
  const add = use(AddQuote);
  const compareTrigger = useRef<HTMLButtonElement>(null);
  const [active, setActive] = useState({ source, spec });
  const [search, setSearch] = useState("");
  const [category, setCategory] = useState("all");
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [sort, setSort] = useState<Sorting | undefined>(undefined);
  const [note, setNote] = useState("");
  const [comparing, setComparing] = useState(false);
  const [quotedAt, setQuotedAt] = useState<string | null>(null);

  const dirty = selected.size > 0 || note.trim().length > 0 || comparing || quotedAt !== null;

  if (source !== active.source && !dirty) {
    setActive({ source, spec });
    setSearch("");
    setCategory("all");
    setSort(undefined);
  }
  const stale = source !== active.source;
  if (stale && comparing) setComparing(false);

  const current = active.spec;
  const rows = useMemo<Row[]>(
    () =>
      current.rows.map((row, index) => {
        const cells = current.columns.map((col) => row[col.key] ?? null);
        return {
          id: String(index),
          cells,
          text: cells.map((cell) => (typeof cell === "number" ? String(cell) : show(cell))),
        };
      }),
    [current],
  );

  const filterColIndex = current.filterBy ? current.columns.findIndex((c) => c.key === current.filterBy) : -1;
  const filterColumn = filterColIndex >= 0 ? current.columns[filterColIndex] : undefined;
  const categories = useMemo(
    () => (current.filterBy ? tableFilterValues(current.rows, current.filterBy) : []),
    [current],
  );

  const query = search.trim().toLowerCase();
  const visible = useMemo(
    () =>
      rows.filter((row) => {
        if (filterColIndex >= 0 && category !== "all") {
          const val = row.cells[filterColIndex];
          if (typeof val !== "string" || val.trim() !== category) return false;
        }
        return !query || row.text.some((cell) => cell.toLowerCase().includes(query));
      }),
    [rows, filterColIndex, category, query],
  );

  const ordered = useMemo(() => sortedRows(visible, sort), [visible, sort]);
  const chosen = useMemo(
    () => (selected.size ? ordered.filter((r) => selected.has(r.id)) : ordered),
    [ordered, selected],
  );
  const headers = current.columns.map((c) => c.label);
  const words = useMemo(
    () => (selected.size && add ? formatReplyTableQuote(current, chosen, note) : ""),
    [selected.size, add, current, chosen, note],
  );
  const tooLong = words.length > MAX_QUOTE_CHARS;
  const selectionSnapshot = useMemo(
    () => JSON.stringify([chosen.map((r) => r.id), note.trim()]),
    [chosen, note],
  );
  const justQuoted = quotedAt !== null && quotedAt === selectionSnapshot;
  const editedAfterQuote = quotedAt !== null && quotedAt !== selectionSnapshot;

  const handleSelect = (next: Set<string>) => {
    if (current.selection === "single") {
      const added = [...next].filter((id) => !selected.has(id));
      if (added.length === 1) setSelected(new Set([added[0]!]));
      else if (added.length > 1) setSelected(selected.size > 0 ? new Set() : new Set([added[0]!]));
      else setSelected(new Set());
      return;
    }
    setSelected(next);
  };

  const loadUpdated = () => {
    setActive({ source, spec });
    setSearch("");
    setCategory("all");
    setSelected(new Set());
    setSort(undefined);
    setNote("");
    setComparing(false);
    setQuotedAt(null);
  };

  const quoteSelection = () => {
    if (!add || !words || stale || tooLong) return;
    setQuotedAt(selectionSnapshot);
    add(words);
  };

  if (comparing && !stale && chosen.length > 1) {
    return (
      <Compare
        title={current.title}
        headers={headers}
        rows={chosen}
        quote={
          add
            ? (text) => {
                setQuotedAt(selectionSnapshot);
                add(text);
              }
            : undefined
        }
        onBack={() => {
          setComparing(false);
          requestAnimationFrame(() => compareTrigger.current?.focus());
        }}
      />
    );
  }

  const count = selected.size
    ? t("{n} selected", { n: chosen.length })
    : query || category !== "all"
      ? t("{shown} of {total} rows", { shown: visible.length, total: rows.length })
      : tn(rows.length, "1 row", "{n} rows");

  const quoteReason = stale
    ? t("Load the updated block before quoting.")
    : tooLong
      ? t("Select up to 4,000 characters")
      : undefined;

  return (
    <div className="min-w-0 space-y-3">
      {stale && (
        <div
          role="alert"
          className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-line-strong bg-inner px-3 py-2 text-sm"
        >
          <p className="min-w-0 flex-1 text-fg">
            {t("This block changed. Review the updated version before quoting.")}
          </p>
          <Button size="sm" icon={RefreshCw} onClick={loadUpdated}>
            {t("Load updated block")}
          </Button>
        </div>
      )}
      {current.description && (
        <p className="text-sm text-fg2 wrap-anywhere" dir="auto">
          {current.description}
        </p>
      )}
      <div className="flex flex-wrap items-center gap-2">
        <SearchField
          className="flex-1 basis-40"
          placeholder={t("Filter rows")}
          value={search}
          onChange={(next) => {
            setSearch(next);
            setSelected(new Set());
          }}
        />
        {filterColumn && categories.length > 1 && (
          <Select
            quiet
            className="max-w-full"
            label={t("Filter by {name}", { name: filterColumn.label })}
            value={category}
            onChange={(next) => {
              setCategory(next);
              setSelected(new Set());
            }}
            options={[
              { value: "all", label: t("All {name}", { name: filterColumn.label }) },
              ...categories.map((item) => ({ value: item, label: item })),
            ]}
          />
        )}
      </div>

      {!visible.length ? (
        <p className="py-4 text-sm text-fg2">{t("No matching rows")}</p>
      ) : (
        <div className="min-w-0 [&_th_button]:max-w-full [&_th_button]:whitespace-normal [&_th_button]:wrap-anywhere [&_td_span]:whitespace-pre-wrap [&_td_span]:wrap-anywhere">
          <Table<Row>
            label={current.title}
            rows={ordered}
            id={(r) => r.id}
            className="max-h-80"
            selected={selected}
            onSelect={handleSelect}
            sort={sort}
            onSort={setSort}
            columns={current.columns.map((col, i) => ({
              id: String(i),
              title: col.label,
              width: current.columns.length === 3 ? "6.5rem" : current.columns.length > 3 ? "9rem" : "7rem",
              align: col.numeric || rows.some((r) => isMoney(r.cells[i])) ? "right" : "left",
              cell: (row) => <span title={row.text[i]}>{row.text[i]}</span>,
            }))}
          />
        </div>
      )}

      {add && selected.size > 0 && !stale && (
        <Input
          aria-label={t("Note for your reply")}
          placeholder={t("Add a short note to include with your selection")}
          maxLength={280}
          value={note}
          onChange={(e) => setNote(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.nativeEvent.isComposing) {
              e.preventDefault();
              quoteSelection();
            }
          }}
        />
      )}

      <div className="flex flex-wrap items-center gap-x-2 gap-y-2 border-t border-line pt-2 text-sm">
        <span role="status" className="nums text-fg2">
          {justQuoted
            ? t("Added to your draft. Review and send when ready.")
            : editedAfterQuote
              ? t("Edited since adding to draft.")
              : count}
        </span>
        {selected.size > 0 && (
          <Button
            kind="ghost"
            size="sm"
            onClick={() => {
              setSelected(new Set());
              setNote("");
            }}
          >
            {t("Clear selection")}
          </Button>
        )}
        {visible.length > 0 && (
          <div className="ml-auto flex flex-wrap items-center justify-end gap-1">
            {current.selection === "multiple" && selected.size > 1 && chosen.length > 1 && !stale && (
              <Button
                ref={compareTrigger}
                size="sm"
                icon={Columns2}
                why={chosen.length > 6 && t("Select up to 6 rows to compare")}
                onClick={() => setComparing(true)}
              >
                {t("Compare selected")}
              </Button>
            )}
            {add && selected.size > 0 && (
              <Button kind="primary" size="sm" icon={Quote} why={quoteReason} onClick={quoteSelection}>
                {t("Quote rows in draft")}
              </Button>
            )}
            <Button
              size="sm"
              kind="ghost"
              icon={Download}
              onClick={() => downloadCsv(current.title, headers, chosen)}
            >
              {selected.size ? t("Download selected CSV") : t("Download CSV")}
            </Button>
          </div>
        )}
      </div>
    </div>
  );
}
