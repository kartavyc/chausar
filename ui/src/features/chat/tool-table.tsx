import { ChevronRight, Table2 } from "lucide-react";
import { use, useMemo, useState } from "react";
import type { ToolPart } from "@/engine";
import { t, tn } from "@/i18n";
import { ChatApp, AddQuote } from "./apps";
import { View } from "@/kit/view";
import { toolTable } from "./tool-rows";

export function ToolTable({ step }: { step: ToolPart }) {
  const result = useMemo(() => toolTable(step), [step]);
  const [open, show] = useState(false);
  if (!result) return null;
  const { total, table, omitted } = result;
  const title = t("External data from {tool}", { tool: result.source });
  const notice = [
    t("Saved results from this tool call. Check them before using them."),
    total > table.rows.length && t("Showing the first {n} of {total} rows.", { n: table.rows.length, total }),
    omitted && t("Some fields are omitted. See the original result in Steps."),
  ]
    .filter(Boolean)
    .join(" ");
  return (
    <div className="my-2 min-w-0">
      <button
        type="button"
        aria-expanded={open}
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
      {open && (
        <ChatApp title={title}>
          <TableBody title={title} notice={notice} table={table} />
        </ChatApp>
      )}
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
  return (
    <div className="min-w-0 [&_th_button]:max-w-full [&_th_button]:whitespace-normal [&_th_button]:wrap-anywhere [&_td_span]:whitespace-pre-wrap [&_td_span]:wrap-anywhere">
      <p className="mb-3 text-sm text-fg2">{notice}</p>
      <View spec={table} explore={{ title, expanded: true, quote: quote ?? undefined }} />
    </div>
  );
}
