import type { HomeBriefing, Item } from "@/contracts";
import { type ReactNode, useState } from "react";
import { ChevronRight } from "lucide-react";
import { useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { Section, clock, date } from "@/kit";
import { openPanel } from "@/shell/panel";
import { Link } from "@/shell/router";
import { amounts, idsOf, samePayments } from "./figures";
import { recordPlace } from "./places";

const linkLook = "underline decoration-line underline-offset-4 hover:decoration-fg";

/** A figure that opens the records it was added up from: the one record, or the list of them. */
export function Fig({ ids, list, children }: { ids: string[]; list: string; children: ReactNode }) {
  const one = ids.length === 1 ? recordPlace(ids[0] ?? "") : null;
  if (one?.panel)
    return (
      <button
        type="button"
        className={`nums max-w-full text-left wrap-anywhere ${linkLook}`}
        onClick={() => openPanel(one.panel, one.id)}
      >
        {children}
      </button>
    );
  return (
    <Link to={list} className={`nums max-w-full text-left wrap-anywhere ${linkLook}`}>
      {children}
    </Link>
  );
}

/** A few records by name, each opening its own record. */
function Named({ items, timed, day }: { items: Item[]; timed?: boolean; day: string }) {
  const { timezone } = useWorkspace();
  const [expanded, setExpanded] = useState(false);
  const limit = timed ? 2 : 3;
  return (
    <div className="mt-1">
      {(expanded ? items : items.slice(0, limit)).map((item) => (
        <button
          key={item.id}
          type="button"
          className="group flex min-h-9 w-full items-center gap-3 rounded-md py-1.5 text-left hover:text-accent-text touch:min-h-11"
          onClick={() => openPanel("record", item.id)}
        >
          {timed && typeof item.when === "number" && (
            <span className="nums shrink-0 text-sm text-fg2">{clock(item.when, { timeZone: timezone })}</span>
          )}
          <span className="min-w-0 flex-1 font-medium wrap-anywhere">
            {item.title}
            {!timed &&
              typeof item.when === "string" &&
              /^\d{4}-\d{2}-\d{2}$/.test(item.when) &&
              Number.isFinite(Date.parse(item.when)) && (
                <span
                  className={
                    item.when < day ? "block text-sm text-fail" : "block text-sm font-normal text-fg2"
                  }
                >
                  {item.when < day && <>{t("Overdue")} · </>}
                  {date(Date.parse(item.when), { timeZone: "UTC" })}
                </span>
              )}
          </span>
          <ChevronRight size={15} className="shrink-0 text-mute group-hover:text-accent-text" aria-hidden />
        </button>
      ))}
      {items.length > limit && (
        <button
          type="button"
          aria-expanded={expanded}
          onClick={() => setExpanded(!expanded)}
          className="min-h-8 rounded text-sm font-medium text-accent-text hover:underline"
        >
          {expanded ? t("Show less") : t("Show {n} more", { n: items.length - limit })}
        </button>
      )}
    </div>
  );
}

/**
 * The briefing: since the person last looked, then what is planned, due and waiting; in the
 * evening, the end of the day and tomorrow. Figures come from the engine, each opens its records.
 * What needs the person and what is worth doing next have their own sections, so they are not here.
 */
/** One of the person's own to-dos in the running plan. */
export type Yours = { task_id: string; title: string };

export function Briefing({ b, yours = [] }: { b?: HomeBriefing; yours?: Yours[] }) {
  const eod = b?.kind === "end_of_day";
  const title = eod ? t("End of the day") : t("Daily briefing");
  // The person's own to-dos in the running plan are today's too, so Today never says nothing is waiting.
  const mine: ReactNode =
    yours.length > 0 ? (
      <>
        {tn(yours.length, "1 thing of yours to do:", "{n} things of yours to do:")}{" "}
        {yours.map((y, i) => (
          <span key={y.task_id}>
            {i > 0 && ", "}
            <button type="button" className={linkLook} onClick={() => openPanel("task", y.task_id)}>
              {y.title}
            </button>
          </span>
        ))}
      </>
    ) : null;
  // Plan tasks remain available even if the briefing failed or is unavailable.
  if (!b) return mine ? <Section title={title}>{mine}</Section> : null;
  const s = b.since;
  const sinceIn = s ? amounts(s.received) : "";
  const lines: ReactNode[] = mine ? [mine] : [];
  if (s && (sinceIn || s.messages > 0)) {
    lines.push(
      <>
        {t("Since you last looked:")}{" "}
        {sinceIn && (
          <Fig ids={idsOf(s.received)} list="/money?view=payment">
            {t("{amount} received", { amount: sinceIn })}
          </Fig>
        )}
        {sinceIn && s.messages > 0 && ", "}
        {s.messages > 0 && (
          <Link to="/inbox" className={linkLook}>
            {tn(s.messages, "1 new message", "{n} new messages")}
          </Link>
        )}
      </>,
    );
  }
  // All open invoices, including older ones. The monthly goal has a
  // narrower scope and cannot substitute for this balance.
  const owed = amounts(b.outstanding);
  if (owed)
    lines.push(
      <Fig ids={idsOf(b.outstanding)} list="/money">
        {t("{amount} still owed across all invoices", { amount: owed })}
      </Fig>,
    );
  const got = amounts(b.received);
  // Show a single figure when both periods cover exactly the same payments.
  const paymentIds = idsOf(b.received);
  const same = s && samePayments(b.received, s.received);
  if (got && !same)
    lines.push(
      <Fig ids={paymentIds} list="/money?view=payment">
        {t("{amount} received today", { amount: got })}
      </Fig>,
    );
  if (b.appointments.length)
    lines.push(
      <>
        <div className="text-sm font-medium text-fg2">
          {eod
            ? tn(b.appointments.length, "1 appointment tomorrow", "{n} appointments tomorrow")
            : tn(b.appointments.length, "1 appointment today", "{n} appointments today")}
        </div>
        <Named items={b.appointments} timed day={b.day} />
      </>,
    );
  if (b.commitments.length)
    lines.push(
      <>
        <div className="text-sm font-medium text-fg2">
          {eod
            ? tn(b.commitments.length, "1 promise due by tomorrow", "{n} promises due by tomorrow")
            : tn(b.commitments.length, "1 promise due", "{n} promises due")}
        </div>
        <Named items={b.commitments} day={b.day} />
      </>,
    );
  if (b.invoices_due.length) {
    const due = amounts(b.due ?? {});
    const words = eod
      ? tn(b.invoices_due.length, "1 invoice due tomorrow", "{n} invoices due tomorrow")
      : tn(b.invoices_due.length, "1 invoice due today", "{n} invoices due today");
    lines.push(
      <Fig ids={b.invoices_due.map((i) => i.id)} list="/money">
        {due ? t("{what}, {amount}", { what: words, amount: due }) : words}
      </Fig>,
    );
  }
  if (b.drafts_to_issue.length)
    lines.push(
      <Fig ids={b.drafts_to_issue.map((i) => i.id)} list="/money">
        {tn(
          b.drafts_to_issue.length,
          "1 draft invoice waiting to be issued",
          "{n} draft invoices waiting to be issued",
        )}
      </Fig>,
    );
  if (eod && b.happened.length) {
    const n = b.happened.reduce((a, [, k]) => a + k, 0);
    lines.unshift(
      <Link to="/activity" className={linkLook}>
        {tn(n, "1 change today", "{n} changes today")}
      </Link>,
    );
  }
  if (!lines.length) return null;
  return (
    <Section title={title}>
      <ul className="divide-y divide-line">
        {lines.map((l, i) => (
          // The lines are fixed in kind and order; their position is their identity.
          // oxlint-disable-next-line no-array-index-key
          <li
            key={i}
            className="py-2.5 leading-relaxed wrap-anywhere [&_button]:max-w-full [&_button]:text-left"
          >
            {l}
          </li>
        ))}
      </ul>
    </Section>
  );
}
