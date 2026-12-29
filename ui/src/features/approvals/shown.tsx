/**
 * What a person reads before saying yes (`facts.shown`), the same on every screen that asks: the
 * approvals list, a request opened on the phone or from a notification, a card in chat, Home. The
 * yes is tied to exactly this (`facts.bound`), so nothing here is paraphrased or left out: long text
 * is shortened with a way to open all of it, and what hides in text is shown as the engine marked it.
 * Labels and warnings are the engine's words and are translated; what leaves is shown as it is.
 * Lines the asker wrote (`written`: the input in words) stand apart under their own heading, label as
 * written and never translated, so no label an agent picks can pass for one of Chausar's own lines.
 */
import { useId, useState } from "react";
import type { Shown, ShownChange } from "@/contracts";
import { t } from "@/i18n";
import { said as engine } from "@/i18n/said";
import { Button, StateIcon, cx } from "@/kit";
import { reviewText } from "./review-words";

const isBig = (text: string) => text.length > 420 || text.split("\n").length > 7;

/** Past this many lines the list scrolls inside the card, so a long "all of it" list stays whole. */
export const SCROLLS_AFTER = 12;

export function ShownList({ shown, all, tool }: { shown: Shown[]; all?: boolean; tool?: string }) {
  const long = shown.length > SCROLLS_AFTER;
  const own = shown.filter((s) => !s.written);
  const written = shown.filter((s) => s.written);
  // Several of these lists can stand in one window, so the heading's id is this list's own.
  const heading = useId();
  return (
    <div
      className={cx("flex flex-col gap-2", long && "max-h-[60vh] overflow-y-auto overscroll-contain pr-1")}
      role={long ? "group" : undefined}
      tabIndex={long ? 0 : undefined}
      aria-label={long ? t("Everything this covers, {n} lines", { n: shown.length }) : undefined}
      data-scrolls={long ? "" : undefined}
    >
      {own.length > 0 && (
        <dl className="flex flex-col gap-2">
          {own.map((s, i) => (
            <ShownItem key={`${s.label}-${i}`} item={s} all={all} tool={tool} />
          ))}
        </dl>
      )}
      {written.length > 0 && (
        <div role="group" aria-labelledby={heading} data-written="" className="flex flex-col gap-2">
          <p
            id={heading}
            className={cx("text-sm text-fg2", own.length > 0 && "mt-1 border-t border-line pt-2")}
          >
            {t("As written by whoever asks, not read by Chausar from your records")}
          </p>
          <dl className="flex flex-col gap-2">
            {written.map((s, i) => (
              <ShownItem key={`w-${s.label}-${i}`} item={s} all={all} tool={tool} />
            ))}
          </dl>
        </div>
      )}
    </div>
  );
}

export function ShownItem({ item: s, all, tool }: { item: Shown; all?: boolean; tool?: string }) {
  const text = s.display ?? s.text;
  const big = isBig(text);
  const [open, setOpen] = useState(Boolean(all));
  return (
    <div className="grid min-w-0 grid-cols-[minmax(0,28%)_minmax(0,1fr)] @max-[19rem]/approval:grid-cols-1 gap-x-3 wrap-anywhere">
      <dt className="text-sm leading-5 text-fg2">{s.written ? `“${s.label}”` : engine(s.label)}</dt>
      <dd className="min-w-0">
        {s.before != null && (
          <p className="whitespace-pre-wrap wrap-anywhere text-mute line-through">{s.before}</p>
        )}
        <p className={cx("whitespace-pre-wrap wrap-anywhere", big && !all && !open && "line-clamp-6")}>
          {reviewText(s, tool)}
        </p>
        {big && !all && (
          <Button
            kind="ghost"
            size="sm"
            className="-ml-2.5 mt-1"
            aria-expanded={open}
            onClick={() => setOpen(!open)}
          >
            {open ? t("Show less") : t("Show all of it")}
          </Button>
        )}
        {s.warning && (
          <p className="mt-1.5 flex items-start gap-1.5 text-sm">
            <StateIcon tone="needs" /> {engine(s.warning)}
          </p>
        )}
      </dd>
    </div>
  );
}

/** What changed since the person opened it, from what to what. */
export function ChangedList({ changes }: { changes: ShownChange[] }) {
  if (!changes.length) return null;
  return (
    <dl className="mt-2 grid grid-cols-[minmax(0,28%)_minmax(0,1fr)] gap-x-4 gap-y-1 text-sm">
      {changes.map((c, i) => (
        <div key={`${c.label}-${i}`} className="contents">
          <dt className="text-mute">{engine(c.label)}</dt>
          <dd className="min-w-0 whitespace-pre-wrap wrap-anywhere">
            {c.before != null && <span className="text-mute line-through">{c.before}</span>}
            {c.before != null && c.after != null && " "}
            {c.after != null && <span>{engine(c.after)}</span>}
          </dd>
        </div>
      ))}
    </dl>
  );
}
