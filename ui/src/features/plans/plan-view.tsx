/** The whole plan, the same beside a conversation and on its own page. */
import { Pencil } from "lucide-react";
import { type ReactNode, useState } from "react";
import type { Plan, PlanSection } from "@/contracts";
import { useAction } from "@/engine";
import { t } from "@/i18n";
import { Button, IconButton, List, Row, Section, StateLabel, date } from "@/kit";
import { useMay } from "@/shell/role";
import { Difference, SumsChange } from "./changes";
import { type Part, EditPart, canEdit } from "./edit";
import { Assumed, Claims, Sums } from "./sums";
import { Switching } from "./switching";
import { Lines } from "./ways-panel";
import { bodyOf, planWords, sections } from "./words";
import { Missing } from "./write";

export const PlanStateLine = ({ plan }: { plan: Plan }) => (
  <div className="mb-6 mt-1.5 text-sm">
    <StateLabel state={plan.state} words={planWords} />
  </div>
);

export function PlanView({ plan: p, heading = true }: { plan: Plan; heading?: boolean }) {
  const [editing, setEditing] = useState<Part | null>(null);
  const may = useMay("plans.save") && p.state !== "ended";
  const b = bodyOf(p);
  /** A section, with its pencil, or the words that it is still empty. */
  const part = (id: PlanSection, full: boolean, children: ReactNode) => (
    <Section
      key={id}
      title={t(sections[id])}
      aside={
        may &&
        canEdit(id) && (
          <IconButton
            size="sm"
            icon={Pencil}
            label={t("Change: {section}", { section: t(sections[id]) })}
            onClick={() => setEditing(id as Part)}
          />
        )
      }
    >
      {full ? children : <p className="text-mute">{t("Still empty")}</p>}
    </Section>
  );
  const who = (w: string) => (w === "you" ? t("You") : w);
  return (
    <>
      {heading && (
        <>
          <h3 className="text-lg font-semibold text-balance">{b.title}</h3>
          <PlanStateLine plan={p} />
        </>
      )}
      <WaitingChange plan={p} />
      <Switching plan={p} />
      {p.missing.length > 0 && p.state === "draft" && <Missing plan={p} />}
      {part("problem", Boolean(b.problem), <p>{b.problem}</p>)}
      {part("offer", Boolean(b.offer), <p>{b.offer}</p>)}
      {part(
        "customers",
        Boolean(b.customers.who),
        <div className="flex flex-col gap-2">
          <p>{b.customers.who}</p>
          <p>{b.customers.found}</p>
          <p className="text-fg2">{b.customers.example}</p>
        </div>,
      )}
      {part("reach", b.reach.length > 0, <Lines all={b.reach} />)}
      {part(
        "why_you",
        Boolean(b.why_you),
        <>
          <p>{b.why_you}</p>
          {p.facts.length > 0 && (
            <p className="mt-1.5 text-sm text-mute">
              {t("Rests on: {facts}", { facts: p.facts.map((f) => f.text).join("; ") })}
            </p>
          )}
        </>,
      )}
      {part("delivery", b.delivery.length > 0, <Lines all={b.delivery} />)}
      {b.tools.length > 0 && (
        <Section title={t("What you need for it")}>
          <Lines all={b.tools} />
        </Section>
      )}
      {part(
        "figures",
        Boolean(b.figures && p.sums),
        b.figures && p.sums && (
          <>
            <Sums sums={p.sums} />
            <details className="mt-4">
              <summary className="cursor-pointer font-medium">{t("What we assume")}</summary>
              <div className="mt-2">
                <Assumed figures={b.figures} claims={b.claims} />
              </div>
            </details>
          </>
        ),
      )}
      {part("pricing", Boolean(b.pricing), <p>{b.pricing}</p>)}
      {part(
        "risks",
        b.risks.length > 0,
        <List>
          {b.risks.map((r, i) => (
            <Row
              key={i}
              stack
              title={<span className="font-normal">{r.what}</span>}
              sub={t("First sign: {sign}. Then: {answer}", {
                sign: r.sign.replace(/\.$/, ""),
                answer: r.then,
              })}
            />
          ))}
        </List>,
      )}
      {part(
        "milestones",
        b.milestones.length > 0,
        <List>
          {b.milestones.map((m, i) => (
            <Row
              key={i}
              title={<span className="font-normal">{m.what}</span>}
              sub={m.sign}
              meta={date(Date.parse(`${m.by}T12:00:00`))}
            />
          ))}
        </List>,
      )}
      {part(
        "duties",
        b.duties.length > 0,
        <List>
          {b.duties.map((d, i) => (
            <Row key={i} title={who(d.who)} sub={d.does} />
          ))}
        </List>,
      )}
      {b.depends.length > 0 && (
        <Section title={t("What depends on what")}>
          <Lines all={b.depends} />
        </Section>
      )}
      {part(
        "week",
        b.week.length > 0,
        <List>
          {b.week.map((g, i) => (
            <Row key={i} title={<span className="font-normal">{g.what}</span>} meta={g.target} />
          ))}
        </List>,
      )}
      {part("day", b.day.length > 0, <Lines all={b.day} />)}
      {part(
        "quality",
        b.quality.length > 0,
        <List>
          {b.quality.map((q, i) => (
            <Row key={i} title={<span className="font-normal">{q.what}</span>} sub={q.evidence} />
          ))}
        </List>,
      )}
      {part("numbers", b.numbers.length > 0, <Lines all={b.numbers} />)}
      {part(
        "first_task",
        Boolean(b.first_task),
        b.first_task && (
          <>
            <p className="font-medium">{b.first_task.title}</p>
            <p className="mt-1">{b.first_task.brief}</p>
            <p className="mt-1 text-fg2">{b.first_task.outcome}</p>
          </>
        ),
      )}
      {b.claims.length > 0 && (
        <Section title={t("Where the facts are from")}>
          <Claims claims={b.claims} />
        </Section>
      )}
      {editing && <EditPart plan={p} part={editing} onClose={() => setEditing(null)} />}
    </>
  );
}

/** Somebody else wants the running plan changed: what, why, and what it does to the sums. */
function WaitingChange({ plan: p }: { plan: Plan }) {
  const accept = useAction("plans.accept");
  const decline = useAction("plans.decline");
  const may = useMay("plans.accept");
  const w = p.waiting;
  if (!w) return null;
  const answer = { id: p.id, change_id: w.id };
  return (
    <section aria-label={t("A change waits for you")} className="mb-8 rounded-md bg-inner px-3 py-3">
      <h4 className="font-semibold">{t("A change waits for you")}</h4>
      <p className="mb-3 mt-1">{w.why}</p>
      <Difference changes={w.changes} currency={p.sums?.month.left.currency} />
      <SumsChange before={p.sums} after={w.after} />
      {may && (
        <div className="mt-4 flex flex-wrap gap-2">
          <Button
            kind="primary"
            busy={accept.isPending}
            disabled={decline.isPending}
            onClick={() => accept.mutate(answer)}
          >
            {t("Change the plan")}
          </Button>
          <Button busy={decline.isPending} disabled={accept.isPending} onClick={() => decline.mutate(answer)}>
            {t("Leave it as it is")}
          </Button>
        </div>
      )}
    </section>
  );
}
