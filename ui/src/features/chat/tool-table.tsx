import { ChevronRight, Table2 } from "lucide-react";
import { use, useId, useMemo, useState } from "react";
import type { ToolPart } from "@/engine";
import { t, tn } from "@/i18n";
import { ChatApp, AddQuote } from "./apps";
import { Button, SearchField, Table } from "@/kit";
import { toolTable } from "./tool-rows";

export function ToolTable({ step }: { step: ToolPart }) {
  const result = useMemo(() => toolTable(step), [step]);
  const [open, show] = useState(false);
  const region = useId();
  if (!result) return null;
  const { total, table, omitted } = result;
  const title = t("External data from {tool}", { tool: result.source });
  const notice = [
    t("Saved results from this tool call. Check them before using them."),
    total > table.rows.length && t("Showing the first {n} of {total} rows.", { n: table.rows.length, total }),
    omitted && t("Some fields are omitted."),
  ]
    .filter(Boolean)
    .join(" ");
  return (
    <div className="my-2 min-w-0">
      <button
        type="button"
        aria-expanded={open}
        aria-controls={region}
        onClick={() => show(!open)}
        className="flex max-w-full items-center gap-2 rounded-md border border-line bg-surface px-3 py-2 text-left text-sm hover:bg-hover"
      >
        <Table2 size={16} className="shrink-0 text-accent-text" aria-hidden />
        <span className="shrink-0 font-medium">
          {tn(table.rows.length, "Explore one row", "Explore {n} rows")}
        </span>
        <span title={step.name} className="truncate text-mute">
          {result.source}
        </span>
        <ChevronRight size={15} className={open ? "shrink-0 rotate-90" : "shrink-0"} aria-hidden />
      </button>
      <div id={region} hidden={!open}>
        {open && (
          <ChatApp title={title}>
            <TableBody key={JSON.stringify([title, table])} title={title} notice={notice} table={table} />
          </ChatApp>
        )}
      </div>
    </div>
  );
}

function TableBody({
  title,
  notice,
  table,
}: {
  title: string;
  notice: string;
  table: NonNullable<ReturnType<typeof toolTable>>["table"];
}) {
  const quote = use(AddQuote);
  const [search, setSearch] = useState("");
  const [selected, setSelected] = useState(new Set<string>());
  const [review, setReview] = useState(false);
  const rows = table.rows.map((cells, index) => ({ id: String(index), cells }));
  const text = (value: unknown) => (value == null ? "" : String(value));
  const normalized = (value: string) => value.normalize("NFC").toLocaleLowerCase();
  const query = normalized(search.trim());
  const visible = rows.filter((row) =>
    table.columns.some(({ key }) => normalized(text(row.cells[key])).includes(query)),
  );
  const chosen = rows.filter((row) => selected.has(row.id));
  const words = [
    title,
    table.columns.map((column) => column.label).join(" | "),
    ...chosen.map((row) => table.columns.map(({ key }) => text(row.cells[key])).join(" | ")),
  ].join("\n");
  const tooLong = words.length > 4000;
  const toggleVisible = () => {
    const next = new Set(selected);
    const remove = visible.every((row) => next.has(row.id));
    for (const row of visible) {
      if (remove) next.delete(row.id);
      else next.add(row.id);
    }
    setSelected(next);
  };
  return (
    <div className="min-w-0 space-y-3 [&_td_span]:whitespace-pre-wrap [&_td_span]:wrap-anywhere">
      <p className="text-sm text-fg2">{notice}</p>
      {review ? (
        <section aria-label={t("Review selected rows")} className="space-y-3">
          <p className="text-sm text-fg2">
            {t("Check these external results before adding them to your draft.")}
          </p>
          <pre className="max-h-80 overflow-auto whitespace-pre-wrap break-words rounded border border-line p-3 text-sm">
            {words}
          </pre>
          <div className="flex flex-wrap gap-2">
            <Button size="sm" onClick={() => setReview(false)}>
              {t("Back to results")}
            </Button>
            <Button size="sm" onClick={() => quote?.(words)}>
              {t("Add reviewed rows to draft")}
            </Button>
          </div>
        </section>
      ) : (
        <>
          <SearchField
            aria-label={t("Filter rows")}
            placeholder={t("Filter rows")}
            value={search}
            onChange={(value) => setSearch(value.slice(0, 256))}
          />
          <div className="flex flex-wrap items-center gap-2 text-sm">
            <span role="status">{t("{n} selected across all results", { n: selected.size })}</span>
            {visible.length > 0 && (
              <Button size="sm" kind="ghost" onClick={toggleVisible}>
                {visible.every((row) => selected.has(row.id))
                  ? t("Deselect visible rows")
                  : t("Select visible rows")}
              </Button>
            )}
            {selected.size > 0 && (
              <Button size="sm" kind="ghost" onClick={() => setSelected(new Set())}>
                {t("Clear selection")}
              </Button>
            )}
          </div>
          {visible.length ? (
            <Table<(typeof rows)[number]>
              label={title}
              rows={visible}
              id={(row) => row.id}
              className="max-h-[50vh]"
              selected={new Set(visible.filter((row) => selected.has(row.id)).map((row) => row.id))}
              onSelect={(next) => {
                const updated = new Set(selected);
                for (const row of visible) {
                  if (next.has(row.id)) updated.add(row.id);
                  else updated.delete(row.id);
                }
                setSelected(updated);
              }}
              columns={table.columns.map(({ key, label }) => ({
                id: key,
                title: label,
                width: "9.5rem",
                sort: (row) => text(row.cells[key]),
                cell: (row) => <span dir="auto">{text(row.cells[key])}</span>,
              }))}
            />
          ) : (
            <p className="text-sm text-fg2">{t("No matching rows")}</p>
          )}
          {selected.size > 0 && quote && (
            <div className="space-y-1">
              {tooLong && (
                <p className="text-sm text-fg2">
                  {t("Select fewer rows to keep the quote under 4,000 characters.")}
                </p>
              )}
              <Button
                size="sm"
                why={tooLong ? t("Select fewer rows to keep the quote under 4,000 characters.") : undefined}
                onClick={() => setReview(true)}
              >
                {t("Review selected rows")}
              </Button>
            </div>
          )}
        </>
      )}
    </div>
  );
}
