/** This week in the running plan: its goals, and what the work has found. */
import { Plus } from "lucide-react";
import { useState } from "react";
import type { PlanWeek, PlanEvidence } from "@/contracts";
import { useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, List, Progress, Row, Section, StateLabel, date, clock } from "@/kit";
import { taskWords } from "@/features/work/words";
import { openPanel } from "@/shell/panel";
import { useCan, useMay, useOwner } from "@/shell/role";
import { go } from "@/shell/router";
import { LogProgress } from "./log-progress";
import { useSources } from "./proof";
import { FileProof } from "./file-proof";

/** Nothing is drawn while no plan runs. */
export function Week({ id, onPage, leave = [] }: { id?: string; onPage?: boolean; leave?: string[] }) {
  const week = useOp("plans.week", id ? { id } : {}, { topics: ["plans", "tasks"], every: 300_000 });
  const found = week.data;
  if (!found) return null;
  // What Home already shows elsewhere (the person's own to-dos, under Today) is not said twice.
  const w = { ...found, work: found.work.filter((x) => !leave.includes(x.task_id)) };
  return (
    <>
      <Section
        title={t("This week")}
        aside={
          !onPage && (
            <Button size="sm" kind="ghost" onClick={() => go(`/plans/${w.plan_id}`)}>
              {w.title}
            </Button>
          )
        }
      >
        {w.waiting && !onPage && (
          <p className="mb-3">
            <Button size="sm" onClick={() => go(`/plans/${w.plan_id}`)}>
              {t("A change to the plan waits for you")}
            </Button>
          </p>
        )}
        <ul className="flex flex-col gap-4 py-1">
          {w.goals.map((g) => (
            <Goal
              key={JSON.stringify([w.plan_id, g.what])}
              week={w}
              goal={g}
              refresh={() => void week.refetch()}
            />
          ))}
        </ul>
        {w.next && (
          <p className="mt-4 text-fg2">
            {t("Next step, by {day}: {what}", {
              day: date(Date.parse(`${w.next.by}T12:00:00`)),
              what: w.next.what,
            })}
          </p>
        )}
      </Section>
      {w.work.length > 0 && (
        <Section title={t("Work in the plan")}>
          <List>
            {w.work.map((x) => (
              <Row
                key={x.task_id}
                title={x.title}
                sub={x.result ?? <StateLabel state={x.state} words={taskWords} />}
                meta={x.agent_id ? undefined : t("Yours to do")}
                onOpen={() => openPanel("task", x.task_id)}
              />
            ))}
          </List>
        </Section>
      )}
    </>
  );
}

function Goal({
  week: w,
  goal: g,
  refresh,
}: {
  week: PlanWeek;
  goal: PlanWeek["goals"][number];
  refresh: () => void;
}) {
  const [open, setOpen] = useState(false);
  const owner = useOwner();
  const sources = useSources(owner === true);
  const may = useMay("plans.progress") && sources.length > 0 && w.version !== undefined;
  const zone = { timeZone: useWorkspace().timezone };
  return (
    <li>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <span className="min-w-28 flex-1 wrap-anywhere">{g.what}</span>
        <span className="nums text-fg2">{t("{done} of {target}", { done: g.done, target: g.target })}</span>
        {may && (
          <Button
            size="sm"
            icon={Plus}
            aria-label={t("Log progress for {goal}", { goal: g.what })}
            onClick={() => setOpen(true)}
          >
            {t("Log progress")}
          </Button>
        )}
      </div>
      <Progress value={Math.min(g.done, g.target)} of={g.target} label={g.what} className="mt-1.5" />
      {g.notes.length > 0 && (
        <details className="mt-2 text-sm">
          <summary className="cursor-pointer text-fg2">
            {t("Progress log ({count})", { count: g.notes.length })}
          </summary>
          <ol className="mt-1 divide-y divide-line">
            {g.notes
              .slice()
              .reverse()
              .map((n) => (
                <li key={n.id} className="flex flex-wrap items-baseline gap-x-3 gap-y-1 py-2">
                  <b className="nums">
                    {n.number > 0 ? "+" : ""}
                    {n.number}
                  </b>
                  <time className="text-mute" dateTime={new Date(n.at).toISOString()}>
                    {date(n.at, zone)} · {clock(n.at, zone)}
                  </time>
                  {n.evidence && <EvidenceLink evidence={n.evidence} />}
                  {n.note && <p className="w-full whitespace-pre-wrap wrap-anywhere">{n.note}</p>}
                </li>
              ))}
          </ol>
        </details>
      )}
      {open && may && (
        <LogProgress
          key={String(owner)}
          week={w}
          goal={g}
          owner={owner === true}
          sources={sources}
          close={() => setOpen(false)}
          refresh={refresh}
        />
      )}
    </li>
  );
}

function EvidenceLink({ evidence }: { evidence: PlanEvidence }) {
  const can = useCan();
  if (evidence.kind === "file")
    return can("files.preview") && can("files.get") ? (
      <FileProof id={evidence.id} version={evidence.version} />
    ) : null;
  const { kind, id } = evidence;
  const allowed = can(kind === "record" ? "objects.get" : "tasks.get");
  if (!allowed) return null;
  return (
    <Button size="sm" kind="ghost" onClick={() => openPanel(kind, id)}>
      {kind === "record" ? t("Open record") : t("Open task")}
    </Button>
  );
}
