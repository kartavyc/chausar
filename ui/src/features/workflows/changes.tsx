/** What is different between two versions, one sentence each, with the old and new text to open. */
import { ChevronRight } from "lucide-react";
import { useId, useState } from "react";
import type { WorkflowChange } from "@/contracts";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { cx } from "@/kit";

export function Changes({
  list,
  onPick,
  describe,
  showDetails = false,
  showRemoved = false,
}: {
  list: WorkflowChange[];
  onPick?: (node: string) => void;
  describe?: (change: WorkflowChange) => string;
  showDetails?: boolean;
  showRemoved?: boolean;
}) {
  if (!list.length) return <p className="text-mute">{t("Nothing is different.")}</p>;
  return (
    <ul className="divide-y divide-line">
      {list.map((c, i) => (
        <li key={i} className="py-2">
          <Change
            change={c}
            onPick={showRemoved || c.kind !== "removed" ? onPick : undefined}
            description={describe?.(c)}
            showDetails={showDetails}
          />
        </li>
      ))}
    </ul>
  );
}
const worded = (v: unknown) => (typeof v === "string" ? v : JSON.stringify(v, null, 2));

function Change({
  change: c,
  onPick,
  description,
  showDetails,
}: {
  change: WorkflowChange;
  onPick?: (node: string) => void;
  description?: string;
  showDetails: boolean;
}) {
  const label = useId();
  const [open, setOpen] = useState(showDetails);
  const details = c.before !== undefined || c.after !== undefined;
  return (
    <>
      <div className="flex items-start gap-1">
        <span id={label} className="min-w-0 flex-1 wrap-anywhere">
          {description ?? said(c.text)}
        </span>
        {c.node && onPick && (
          <button
            type="button"
            aria-describedby={label}
            className="shrink-0 rounded-sm px-1 text-sm text-mute hover:text-fg"
            onClick={() => onPick(c.node as string)}
          >
            {t("Show")}
          </button>
        )}
        {details && (
          <button
            type="button"
            aria-describedby={label}
            aria-expanded={open}
            className="flex shrink-0 items-center rounded-sm px-1 text-sm text-mute hover:text-fg"
            onClick={() => setOpen(!open)}
          >
            {t("Details")}
            <ChevronRight size={13} className={cx("transition-transform", open && "rotate-90")} aria-hidden />
          </button>
        )}
      </div>
      {open && (
        <dl className="mt-1.5 grid gap-2 text-sm">
          {(
            [
              [t("Before"), c.before],
              [t("After"), c.after],
            ] as const
          ).map(
            ([name, v]) =>
              v !== undefined &&
              v !== null && (
                <div key={name}>
                  <dt className="text-mute">{name}</dt>
                  <dd className="max-h-48 overflow-auto whitespace-pre-wrap rounded-md border border-line bg-inner px-2.5 py-1.5 wrap-anywhere">
                    {worded(v)}
                  </dd>
                </div>
              ),
          )}
        </dl>
      )}
    </>
  );
}
