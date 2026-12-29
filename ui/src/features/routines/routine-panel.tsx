import { Ellipsis, Pause, Pencil, Play, Trash2 } from "lucide-react";
import { useRef, useState } from "react";
import type { RoutineRow } from "@/contracts";
import { useAction, useHas, useHasAll, useOp } from "@/engine";
import { handsLine, notOwners, sentences } from "@/features/workflows/hands";
import { useNames } from "@/features/workflows/names";
import { QuestionCard } from "@/features/workflows/question";
import { ReadFirst, Reads } from "@/features/workflows/read-first";
import { startPlace } from "@/features/workflows/words";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import {
  Button,
  ErrorNote,
  Facts,
  IconButton,
  List,
  Load,
  Menu,
  Row,
  Section,
  StateLabel,
  Status,
  confirm,
  full,
} from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel, closePanel } from "@/shell/panel";
import { useCan, useMay, useOwner } from "@/shell/role";
import { fileWatchMissingNote, fileWatchReason, isFileWatch } from "./file-watch";
import { Link } from "@/shell/router";
import { CheckInSummary } from "./check-in-ai";
import { RunDestination, useReportDestination } from "./destination";
import { EditRoutine } from "./edit";
import { HistoryChat } from "./history-chat";
import { eventWatch } from "./mcp-event";
import { currentRun, handoffLine, occurrence, routineOrigin } from "./origin";
import { canReviewReply, RoutineReply } from "./reply";
import { CheckScriptReview } from "./script-review";
import { TOPICS, doing, outcomes, states, waits, whenOf } from "./words";

const replyReads = [
  "conversations.get",
  "messages.list",
  "workflows.run_get",
  "runs.list",
  "messages.get",
] as const;

/** One routine: what it does and when, whether it works, and every time it was its turn. */
export default function RoutinePanel({ id }: PanelProps) {
  const q = useOp("routines.get", { id }, { topics: TOPICS });
  const [edit, setEdit] = useState(false);
  const remove = useAction("routines.remove", { onSuccess: closePanel });
  return (
    <Panel
      title={q.data?.title ?? t("Routine")}
      actions={
        q.data &&
        q.data.state !== "removed" && (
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
      {q.isRefetchError && <ErrorNote error={q.error} onRetry={() => void q.refetch()} />}
      <Load query={q}>
        {(r) => (
          <Detail
            r={r}
            onEdit={() => setEdit(true)}
            refresh={q.refetch}
            revisionReady={!q.isFetching && !q.isRefetchError}
          />
        )}
      </Load>
      {edit && q.data && (
        <EditRoutine
          routine={q.data}
          onClose={() => setEdit(false)}
          onSaved={async () => {
            // Review the just-saved routine even if the change notification is delayed.
            await q.refetch();
            setEdit(false);
          }}
        />
      )}
    </Panel>
  );
}

function Recovery({ text, className = "" }: { text: string; className?: string }) {
  const translated = said(text);
  return (
    <span className={`block whitespace-pre-line ${className}`}>
      {translated === text
        ? text
            .split("\n")
            .map((line) => said(line))
            .join("\n")
        : translated}
    </span>
  );
}

function failureNote(note?: string | null) {
  const prefix = "Looking first did not work.";
  if (!note?.startsWith(`${prefix} `)) return said(note);
  const reason = note.slice(prefix.length + 1);
  return `${t("Looking first did not work.")} ${fileWatchMissingNote(reason) ?? said(reason)}`;
}

function Detail({
  r,
  onEdit,
  refresh,
  revisionReady,
}: {
  r: RoutineRow;
  onEdit: () => void;
  refresh: () => Promise<unknown>;
  revisionReady: boolean;
}) {
  const names = useNames();
  const event = eventWatch(r.check);
  const script = r.check?.script;
  const watchesFiles = isFileWatch(r.check);
  const request = useRef<{ id: string; revision: string; key: string } | null>(null);
  const run = useAction("routines.run_now", {
    onSuccess: () => {
      request.current = null;
      void refresh();
    },
  });
  const separate = Boolean(r.last?.run_id && (r.last.outcome === "failed" || r.last.outcome === "stopped"));
  const current = currentRun(r);
  const canSeeRuns = useMay("workflows.run_get");
  const attention = r.attention_run_id ?? r.run_id;
  const owner = useOwner();
  const canTest = useHas("routines.test");
  const canFinish = useHas("routines.finish");
  const ended = r.ends_at != null && r.state === "finished";
  const trial = useAction("routines.test");
  const finish = useAction("routines.finish");
  // Pause and resume change the revision. Keep the run buttons disabled until
  // this panel has read it, even if the profile card has already refreshed.
  const pause = useAction("routines.pause", { onSuccess: () => refresh() });
  const resume = useAction("routines.resume", {
    onSuccess: async () => {
      await refresh();
      setReading(null);
    },
  });
  const canRun = revisionReady && !r.run_id && !pause.isPending && !resume.isPending;
  // As it was when it was opened to be read: the yes is for that, and the engine checks it.
  const [reading, setReading] = useState<RoutineRow | null>(null);
  const destination = useReportDestination(r.do);
  const reviewed = useReportDestination(reading?.do ?? r.do);
  const can = useCan();
  const canOpen = can("conversations.get");
  const supportsReplyReads = useHasAll(replyReads);
  const resolveReply = supportsReplyReads && replyReads.every(can);
  const history = useOp(
    "routines.history",
    { id: r.id, limit: 100 },
    { topics: [...TOPICS, "conversations"] },
  );
  const questions = useOp(
    "workflows.questions",
    { run_id: attention ?? "" },
    { enabled: Boolean(attention && waits(r)), topics: TOPICS },
  );
  return (
    <div className="flex flex-col gap-6">
      <div>
        <StateLabel state={r.state} words={states} />
        <p className="mt-2 whitespace-pre-wrap text-pretty">{doing(r.do, names)}</p>
        {"prompt" in r.do && !r.do.conversation_id && !r.schedule.at && (
          <CheckInSummary choice={r.do.choice} />
        )}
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
      {current && (
        <p role="status" className="text-sm text-fg2">
          {current.notice}{" "}
          {canSeeRuns && (
            <Link className="underline underline-offset-2" to={current.to}>
              {t("Open the current run")}
            </Link>
          )}
        </p>
      )}
      {questions.data?.map((q) => (
        <QuestionCard key={q.id} question={q} />
      ))}
      {waits(r) && !questions.data?.length && (
        <p className="rounded-md border border-wait-ring/60 p-3">
          {waits(r)}{" "}
          <Link className="underline underline-offset-2" to={`/workflows/runs/${attention}`}>
            {t("See what it needs")}
          </Link>
        </p>
      )}
      {r.last?.outcome === "failed" && (
        <div className="rounded-md border border-line p-3">
          {(script || watchesFiles) && !r.last.run_id && (
            <p className="mb-1 font-medium">{t("The check failed before the routine started.")}</p>
          )}
          <p className="wrap-anywhere">{failureNote(r.last.note) ?? t("It did not work last time.")}</p>
          {r.last.recovery && <Recovery text={r.last.recovery} className="mt-1 text-fg2" />}
          {r.last.run_id ? (
            <Link
              className="mt-2 inline-block underline underline-offset-2"
              to={`/workflows/runs/${r.last.run_id}`}
            >
              {t("Review the failed run")}
            </Link>
          ) : (
            !script &&
            !watchesFiles && (
              <p className="mt-1 text-fg2">{t("Check the first step before starting a new run.")}</p>
            )
          )}
        </div>
      )}
      {r.last?.outcome === "quiet" && (
        <p className="text-sm text-fg2">{t("Last time, the check did not start the routine.")}</p>
      )}
      {r.state !== "removed" && (
        <div className="flex flex-wrap gap-2">
          {!ended && !event && (
            <Button
              icon={Play}
              disabled={!canRun}
              busy={run.isPending}
              onClick={async () => {
                if (
                  separate &&
                  !(await confirm({
                    title: t("Start from the beginning?"),
                    about: t(
                      "A new run can repeat work that already finished. Review the earlier run first.",
                    ),
                    action: t("Start a separate run"),
                  }))
                )
                  return;
                if (request.current?.id !== r.id || request.current.revision !== r.revision)
                  request.current = { id: r.id, revision: r.revision, key: crypto.randomUUID() };
                run.mutate({ id: r.id, expected: r.revision, key: request.current.key });
              }}
            >
              {separate ? t("Start a separate run") : t("Do it now")}
            </Button>
          )}
          {!ended && !event && owner && canTest && "prompt" in r.do && (
            <Button
              disabled={!canRun}
              busy={trial.isPending}
              onClick={async () => {
                if (
                  await confirm({
                    title: t("Test in a separate conversation?"),
                    about: t(
                      "This uses AI and runs the preliminary check if set. The agent has no tools. The schedule and the original chat stay unchanged.",
                    ),
                    action: t("Test run"),
                  })
                )
                  trial.mutate({ id: r.id, expected: r.revision, key: crypto.randomUUID() });
              }}
            >
              {t("Test run")}
            </Button>
          )}
          {!ended && owner && canFinish && r.ends_at != null && (
            <Button
              busy={finish.isPending}
              onClick={async () => {
                if (
                  await confirm({
                    title: t("Finish this routine early?"),
                    about: t(
                      "This stops pending checks and cancels open runs. Work already done stays in history.",
                    ),
                    action: t("Finish early"),
                  })
                )
                  finish.mutate({ id: r.id, expected: r.revision });
              }}
            >
              {t("Finish early")}
            </Button>
          )}
          {r.state === "paused" && !script && (
            <Button
              busy={resume.isPending}
              disabled={!destination.ready}
              onClick={() =>
                event || notOwners(r.hands)
                  ? setReading(r)
                  : resume.mutate({ id: r.id, hash: r.hash, expected: r.revision })
              }
            >
              {t("Resume")}
            </Button>
          )}
          {(r.state === "active" || r.state === "failing") && (
            <Button
              icon={Pause}
              busy={pause.isPending}
              onClick={() => pause.mutate({ id: r.id, expected: r.revision })}
            >
              {t("Pause")}
            </Button>
          )}
          <Button icon={Pencil} onClick={onEdit}>
            {t("Change")}
          </Button>
        </div>
      )}
      <Facts
        rows={[
          [t("When"), whenOf(r)],
          [t("Deadline"), r.ends_at != null && full(r.ends_at)],
          [t("Next"), r.next_at && full(r.next_at)],
          [
            t("Looks first"),
            script
              ? t("Check script")
              : watchesFiles
                ? t("Files or folders")
                : r.check && t("Yes, and only goes on if there is something"),
          ],
          [
            t("Reports in"),
            destination.id && destination.ready ? (
              <Link
                className="underline underline-offset-2"
                to={`/chat/${encodeURIComponent(destination.id)}`}
              >
                {destination.label}
              </Link>
            ) : (
              destination.label
            ),
          ],
        ]}
      />
      {script && <CheckScriptReview r={r} refresh={refresh} />}
      {reading && (
        <ReadFirst
          title={t('Switch "{title}" on?', { title: reading.title })}
          about={
            event
              ? t(
                  "This lets the routine check the selected connection for new events at its scheduled times.",
                )
              : undefined
          }
          action={t("Switch it on")}
          busy={resume.isPending}
          onYes={
            reviewed.ready
              ? () =>
                  resume.mutate({
                    id: reading.id,
                    hash: reading.hash,
                    expected: reading.revision,
                    read: true,
                  })
              : undefined
          }
          onClose={() => setReading(null)}
        >
          {reviewed.label && (
            <p className="mb-2 wrap-anywhere">
              {t("Reports in")} · {reviewed.label}
            </p>
          )}
          <Reads
            lines={reading.reads.map((line) =>
              line.startsWith("It checks MCP connection ") ? said(line) : line,
            )}
          />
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
                  title={occurrence(x.at)}
                  sub={
                    <span className="block whitespace-normal wrap-anywhere text-pretty">
                      <span className="block">
                        {owner && fileWatchReason(r, x)} {routineOrigin(x, names)}
                        {x.run_id && <> · {startPlace(x.started_on)}</>}
                      </span>
                      <span className="block">
                        <RunDestination log={x} />
                      </span>
                      {x.outcome === "skipped"
                        ? t("An earlier run was still open.")
                        : x.outcome === "failed"
                          ? failureNote(x.note)
                          : x.note}
                      {x.handoffs?.map((step) => (
                        <span className="block" key={JSON.stringify([step.run_id, step.node_id, step.iter])}>
                          {handoffLine(step)}
                          {step.note && <> · {said(step.note)}</>}
                        </span>
                      ))}
                      {x.recovery && <Recovery text={x.recovery} />}
                    </span>
                  }
                  meta={
                    x.outcome === "quiet" ? (
                      <Status tone="quiet">{t("Skipped by the check")}</Status>
                    ) : (
                      <Status tone={outcomes[x.outcome][0]}>{t(outcomes[x.outcome][1])}</Status>
                    )
                  }
                  actions={
                    <div className="flex flex-col items-end gap-1.5 sm:flex-row sm:items-center">
                      {canSeeRuns && x.outcome === "skipped" && x.provenance?.overlap_run_id && (
                        <Link
                          className="text-sm text-link hover:underline"
                          to={`/workflows/runs/${encodeURIComponent(x.provenance.overlap_run_id)}`}
                        >
                          {t("Open the earlier scheduled run")}
                        </Link>
                      )}
                      {owner && x.run_id && canReviewReply(r, x) && <RoutineReply r={r} runId={x.run_id} />}
                      {resolveReply &&
                        "agent_step" in x &&
                        x.agent_step === true &&
                        x.outcome !== "nothing_new" &&
                        x.outcome !== "completed" && <HistoryChat log={x} />}
                      {canOpen && x.thread_id && (
                        <Link
                          className="text-sm text-link hover:underline"
                          to={`/chat/${encodeURIComponent(x.thread_id)}`}
                        >
                          {t("See the conversation")}
                        </Link>
                      )}
                    </div>
                  }
                  showActions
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
