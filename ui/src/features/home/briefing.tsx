import type { Figure, Item } from "@/contracts";
import type { ReactNode } from "react";
import { useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { Section, clock, money } from "@/kit";
import { openPanel } from "@/shell/panel";
import { Link } from "@/shell/router";
import { recordPlace } from "./places";

const TOPICS = ["objects", "money", "inbox", "insights", "briefings"];
const linkLook = "underline decoration-line underline-offset-4 hover:decoration-fg";

/** Every currency of a figure, as one amount each. */
const amounts = (p: Record<string, Figure>) =>
  Object.values(p)
    .filter((f) => f.minor !== 0)
    .map((f) => money({ minor: f.minor, currency: f.currency }))
    .join(", ");
const idsOf = (p: Record<string, Figure>) => Object.values(p).flatMap((f) => f.ids);

/** A figure that opens the records it was added up from: the one record, or the list of them. */
function Fig({ ids, list, children }: { ids: string[]; list: string; children: ReactNode }) {
  const one = ids.length === 1 ? recordPlace(ids[0] ?? "") : null;
  if (one?.panel)
    return (
      <button type="button" className={`nums ${linkLook}`} onClick={() => openPanel(one.panel, one.id)}>
        {children}
      </button>
    );
  return (
    <Link to={list} className={`nums ${linkLook}`}>
      {children}
    </Link>
  );
}

/** A few records by name, each opening its own record. */
function Named({ items, timed }: { items: Item[]; timed?: boolean }) {
  return (
    <>
      {items.slice(0, 3).map((i, n) => (
        <span key={i.id}>
          {n > 0 && ", "}
          <button type="button" className={linkLook} onClick={() => openPanel("record", i.id)}>
            {timed && typeof i.when === "number" ? `${clock(i.when)} ${i.title}` : i.title}
          </button>
        </span>
      ))}
      {items.length > 3 && t(", and {n} more", { n: items.length - 3 })}
    </>
  );
}

/**
 * The briefing: since the person last looked, then what is planned, due and waiting; in the
 * evening, the end of the day and tomorrow. Figures come from the engine, each opens its records.
 * What needs the person and what is worth doing next have their own sections, so they are not here.
 */
/** One of the person's own to-dos in the running plan. */
export type Yours = { task_id: string; title: string };

export function Briefing({
  updated,
  since,
  yours = [],
  quiet = false,
}: {
  updated: Set<string>;
  since: number;
  yours?: Yours[];
  quiet?: boolean;
}) {
  const q = useOp("briefings.home", { since: since || null }, { topics: TOPICS });
  // The same three Next shows: what it already names is left out here, so nothing is said twice.
  const next = useOp("insights.list", { states: ["open", "review"], limit: 3 }, { topics: ["insights"] });
  const named = new Set((next.data ?? []).slice(0, 3).flatMap((i) => i.evidence));
  for (const id of updated) named.add(id);
  const data = q.data;
  if (!data) return null;
  const b = {
    ...data,
    commitments: data.commitments.filter((i) => !named.has(i.id)),
    appointments: data.appointments.filter((i) => !named.has(i.id)),
  };
  const eod = b.kind === "end_of_day";
  const title = eod ? t("End of the day") : t("Today");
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
  if (b.empty && !mine && quiet) return null;
  if (b.empty && !mine)
    return (
      <Section title={title}>
        <p className="py-1 text-fg2">
          {eod
            ? t("A quiet day: nothing came in, and nothing is planned or due tomorrow.")
            : t("Nothing is planned, due or waiting today.")}
        </p>
      </Section>
    );
  const lines: ReactNode[] = mine ? [mine] : [];
  const s = b.since;
  const sinceIn = s ? amounts(s.received) : "";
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
  const got = amounts(b.received);
  if (got)
    lines.push(
      <Fig ids={idsOf(b.received)} list="/money?view=payment">
        {t("{amount} received today", { amount: got })}
      </Fig>,
    );
  if (b.appointments.length)
    lines.push(
      <>
        {eod
          ? tn(b.appointments.length, "1 appointment tomorrow:", "{n} appointments tomorrow:")
          : tn(b.appointments.length, "1 appointment today:", "{n} appointments today:")}{" "}
        <Named items={b.appointments} timed />
      </>,
    );
  if (b.commitments.length)
    lines.push(
      <>
        {eod
          ? tn(b.commitments.length, "1 promise due by tomorrow:", "{n} promises due by tomorrow:")
          : tn(b.commitments.length, "1 promise due:", "{n} promises due:")}{" "}
        <Named items={b.commitments} />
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
      <ul className="flex flex-col gap-1.5 py-1">
        {lines.map((l, i) => (
          // The lines are fixed in kind and order; their position is their identity.
          // oxlint-disable-next-line no-array-index-key
          <li key={i}>{l}</li>
        ))}
      </ul>
    </Section>
  );
}
