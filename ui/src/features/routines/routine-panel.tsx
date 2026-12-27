import { Ellipsis, Pause, Pencil, Play, Trash2 } from "lucide-react";
import { useState } from "react";
import type { RoutineRow } from "@/contracts";
import { useAction, useOp } from "@/engine";
import { handsLine, notOwners, sentences } from "@/features/workflows/hands";
import { useNames } from "@/features/workflows/names";
import { QuestionCard } from "@/features/workflows/question";
import { ReadFirst, Reads } from "@/features/workflows/read-first";
import { t, tn } from "@/i18n";
import {
  Button,
  Facts,
  IconButton,
  List,
  Load,
  Menu,
  Row,
  Section,
  StateLabel,
  Status,
  Time,
  confirm,
  full,
} from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel, closePanel } from "@/shell/panel";
import { Link } from "@/shell/router";
import { EditRoutine } from "./edit";
import { TOPICS, doing, outcomes, states, waits, whenOf } from "./words";

/** One routine: what it does and when, whether it works, and every time it was its turn. */
export default function RoutinePanel({ id }: PanelProps) {
  const q = useOp("routines.get", { id }, { topics: TOPICS });
  const [edit, setEdit] = useState(false);
  const remove = useAction("routines.remove", { onSuccess: closePanel });
  return (
    <Panel
      title={q.data?.title ?? t("Routine")}
      actions={
        q.data && (
          <Menu
            label={t("More")}
            trigger={<IconButton icon={Ellipsis} label={t("More")} plainTip />}
            items={[
              { label: t("Change"), icon: Pencil, onSelect: () => setEdit(true) },
              {
                label: t("Remove"),
                icon: Trash2,
                danger: true,
                onSelect: () =>
                  void confirm({
                    title: t("Remove “{name}”?", { name: q.data?.title ?? "" }),
                    about: t("It does not run again. What it did stays in the history."),
                    action: t("Remove"),
                    danger: true,
                  }).then((yes) => yes && q.data && remove.mutate({ id, expected: q.data.revision })),
              },
            ]}
          />
        )
      }
    >
      <Load query={q}>{(r) => <Detail r={r} onEdit={() => setEdit(true)} />}</Load>
      {edit && q.data && (
        <EditRoutine routine={q.data} onClose={() => setEdit(false)} onSaved={() => setEdit(false)} />
      )}
    </Panel>
  );
}

function Detail({ r, onEdit }: { r: RoutineRow; onEdit: () => void }) {
  const names = useNames();
  const run = useAction("routines.run_now");
  const pause = useAction("routines.pause");
  const resume = useAction("routines.resume", { onSuccess: () => setReading(null) });
  // As it was when it was opened to be read: the yes is for that, and the engine checks it.
  const [reading, setReading] = useState<RoutineRow | null>(null);
  const history = useOp("routines.history", { id: r.id, limit: 100 }, { topics: TOPICS });
  const questions = useOp(
    "workflows.questions",
    { run_id: r.run_id ?? "" },
    { enabled: Boolean(r.run_id && waits(r)), topics: TOPICS },
  );
  return (
    <div className="flex flex-col gap-6">
      <div>
        <StateLabel state={r.state} words={states} />
        <p className="mt-2 whitespace-pre-wrap text-pretty">{doing(r.do, names)}</p>
        <p className="mt-1 text-sm text-mute">
          {sentences([
            handsLine(r.hands, names),
            notOwners(r.hands) && r.state === "paused" && t("Switching it on makes it yours."),
          ])}
        </p>
        {r.state === "failing" && (
          <p className="mt-2 text-fg2">
            {tn(r.failures, "It did not work last time.", "It did not work {n} times in a row.")}{" "}
            {r.next_at && t("It tries again {when}.", { when: full(r.next_at) })}
          </p>
        )}
      </div>
      {questions.data?.map((q) => (
        <QuestionCard key={q.id} question={q} />
      ))}
      {waits(r) && !questions.data?.length && (
        <p className="rounded-md border border-wait-ring/60 p-3">
          {waits(r)}{" "}
          <Link className="underline underline-offset-2" to={`/workflows/runs/${r.run_id}`}>
            {t("See what it needs")}
          </Link>
        </p>
      )}
      <div className="flex flex-wrap gap-2">
        <Button
          icon={Play}
          busy={run.isPending}
          onClick={() => run.mutate({ id: r.id, expected: r.revision })}
        >
          {t("Do it now")}
        </Button>
        {r.state === "paused" ? (
          <Button
            busy={resume.isPending}
            onClick={() =>
              notOwners(r.hands)
                ? setReading(r)
                : resume.mutate({ id: r.id, hash: r.hash, expected: r.revision })
            }
          >
            {t("Resume")}
          </Button>
        ) : (
          r.state !== "finished" && (
            <Button
              icon={Pause}
              busy={pause.isPending}
              onClick={() => pause.mutate({ id: r.id, expected: r.revision })}
            >
              {t("Pause")}
            </Button>
          )
        )}
        <Button icon={Pencil} onClick={onEdit}>
          {t("Change")}
        </Button>
      </div>
      <Facts
        rows={[
          [t("When"), whenOf(r)],
          [t("Next"), r.next_at && full(r.next_at)],
          [t("Looks first"), r.check && t("Yes, and only goes on if there is something")],
          [
            t("Reports in"),
            "prompt" in r.do && r.do.conversation_id && (
              <Link className="underline underline-offset-2" to={`/chat/${r.do.conversation_id}`}>
                {t("The conversation")}
              </Link>
            ),
          ],
        ]}
      />
      {reading && (
        <ReadFirst
          title={t('Switch "{title}" on?', { title: reading.title })}
          action={t("Switch it on")}
          busy={resume.isPending}
          onYes={() =>
            resume.mutate({ id: reading.id, hash: reading.hash, expected: reading.revision, read: true })
          }
          onClose={() => setReading(null)}
        >
          <Reads lines={reading.reads} />
        </ReadFirst>
      )}
      <Section title={t("History")}>
        <Load
          query={history}
          isEmpty={(h) => !h.length}
          empty={<p className="text-mute">{t("It has not been its turn yet.")}</p>}
        >
          {(h) => (
            <List aria-label={t("History")}>
              {h.map((x) => (
                <Row
                  key={x.id}
                  title={<Time at={x.at} clock />}
                  sub={
                    // What went wrong is read whole, not cut short.
                    <span className="block whitespace-normal text-pretty">
                      {x.note ?? (x.source === "manual" ? t("You asked for it") : undefined)}
                    </span>
                  }
                  meta={<Status tone={outcomes[x.outcome][0]}>{t(outcomes[x.outcome][1])}</Status>}
                  to={x.run_id ? `/workflows/runs/${x.run_id}` : undefined}
                  stack
                />
              ))}
            </List>
          )}
        </Load>
      </Section>
    </div>
  );
}
