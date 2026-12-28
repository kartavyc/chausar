import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, Facts, List, Load, Markdown, Row, Section, StateIcon, StateLabel, Time, date } from "@/kit";
import type { PanelProps } from "@/shell/feature";
import { Panel } from "@/shell/panel";
import { Link } from "@/shell/router";
import { Responsible } from "./people";
import { Finish, Prerequisites } from "./finish";
import { isDependencyProblem, needsActionReview, taskProblem, taskWords } from "./words";
import { Helpers } from "@/features/chat/helpers";
import { Handoff } from "./handoff";
import { FollowUps } from "./follow-ups";
import { taskReview, taskSnapshot, useTaskTeam } from "./review";
import { useMay } from "@/shell/role";
import { openPanel } from "@/shell/panel";
import { setAsideAt } from "./set-aside";
import { ArchiveTask } from "./archive";

/** One task: what was asked, how it went, the proof, and what can be done with it now. */
export default function TaskPanel({ id }: PanelProps) {
  const task = useOp("tasks.get", { id }, { topics: ["runs"] });
  const update = useAction("tasks.update");
  const again = useAction("tasks.handoff");
  const restore = useAction("tasks.restore_set_aside");
  // A viewer sees the task and changes nothing.
  const may = useMay("tasks.update");
  const delegate = useMay("tasks.handoff");
  const { source, current, eligible } = useTaskTeam(task.data);
  const viewProgress = useMay("runs.get");
  const mayRestore = useMay("tasks.restore_set_aside");
  const hasRestore = useHas("tasks.restore_set_aside");
  const mayBringBack = useMay("tasks.restore");
  const pending = again.isPending || update.isPending || restore.isPending;
  return (
    <Panel title={t("Task")} tabTitle={!task.error ? task.data?.title : null}>
      <Load query={task}>
        {(x) => {
          const over = x.state === "done" || x.state === "cancelled" || x.state === "failed";
          const canStart = delegate && eligible && x.state === "todo";
          const retry = x.agent_id ? delegate && eligible : may;
          const ready = !x.waiting_for?.length;
          const parked = setAsideAt(x) != null;
          // Nothing here changes archived work until it is restored.
          const archived = x.archived_at != null;
          const edit = may && !archived;
          const review = needsActionReview(x);
          return (
            <>
              <h3 className="text-lg font-semibold text-balance">{x.title}</h3>
              <div className="mb-5 mt-1.5 text-sm">
                {parked ? t("Task set aside") : <StateLabel state={x.state} words={taskWords} />}
                {archived && (
                  <p className="mt-2 text-fg2">
                    <span className="font-medium text-fg">{t("Task archived")}</span>
                    {" · "}
                    {mayBringBack
                      ? t("Everything about this task is kept. Restore it to change or continue it.")
                      : t("Everything about this task is kept. The owner can restore it.")}
                  </p>
                )}
              </div>
              {x.problem && (!x.waiting_for?.length || !isDependencyProblem(x.problem)) && (
                <div className="mb-5 rounded-md bg-inner px-3 py-2.5">
                  <p>{taskProblem(x.problem)}</p>
                  {review && viewProgress && (
                    <p className="mt-1 text-sm text-fg2">
                      {said(
                        "Open the original run, check what happened, and add a note about what still needs to be done before continuing.",
                      )}
                    </p>
                  )}
                </div>
              )}
              <FollowUps key={`links-${x.id}`} id={x.id} />
              <Prerequisites key={`needs-${x.id}`} task={x} />
              <div className="mb-6 flex flex-wrap gap-2">
                {parked && hasRestore && mayRestore && (
                  <Button kind="primary" busy={restore.isPending} onClick={() => restore.mutate({ id })}>
                    {t("Restore to board")}
                  </Button>
                )}
                {!archived && !review && ready && ((retry && (over || x.state === "stuck")) || canStart) && (
                  <Button
                    kind={x.state === "stuck" || x.state === "failed" ? "primary" : "plain"}
                    busy={update.isPending || again.isPending}
                    onClick={() =>
                      // Giving it to the same teammate starts it again. With nobody, it goes back on the list.
                      x.agent_id
                        ? again.mutate(taskReview(x, current))
                        : update.mutate({
                            id,
                            expected: taskSnapshot(x),
                            event: x.state === "stuck" ? "release" : "reopen",
                          })
                    }
                  >
                    {!x.agent_id
                      ? t("Return to to-do")
                      : canStart
                        ? t("Start task")
                        : x.state === "stuck" || x.state === "failed"
                          ? t("Try again")
                          : t("Do it again")}
                  </Button>
                )}
                {x.conversation_id && (
                  <Button asChild>
                    <Link to={`/chat/${x.conversation_id}`}>{t("See the conversation")}</Link>
                  </Button>
                )}
                {source && (
                  <Button asChild>
                    <Link to={`/chat/${source}`}>{t("Back to team chat")}</Link>
                  </Button>
                )}
                {x.run_id && viewProgress && (
                  <Button kind={review ? "primary" : "plain"} onClick={() => openPanel("run", x.run_id!)}>
                    {t("View progress")}
                  </Button>
                )}
                {edit && !review && <Finish key={`finish-${x.id}`} task={x} disabled={pending} />}
                {edit && !review && (!over || x.state === "failed") && (
                  <Button
                    disabled={pending}
                    kind="ghost"
                    onClick={() => update.mutate({ id, expected: taskSnapshot(x), event: "cancel" })}
                  >
                    {t("Drop it")}
                  </Button>
                )}
                <ArchiveTask key={`archive-${x.id}`} task={x} disabled={pending} />
              </div>
              {x.run_id && <Helpers key={x.run_id} run={{ id: x.run_id }} />}
              <Responsible key={`person-${x.id}`} task={x} disabled={pending} readOnly={archived} />
              <Handoff key={x.id} task={x} disabled={pending || !delegate || review || archived} />
              <Facts
                rows={[
                  [t("Due"), x.due_at && date(x.due_at, { weekday: true })],
                  [t("Done when"), x.outcome],
                  [t("Tried"), x.attempts > 1 && t("{n} times", { n: x.attempts })],
                  [t("Added"), <Time key="at" at={x.created_at} />],
                ]}
              />
              {x.brief && (
                <Section title={t("What was asked")} className="mt-7">
                  <Markdown text={x.brief} />
                </Section>
              )}
              {x.result && (
                <Section title={x.state === "done" ? t("Result") : t("Earlier result")} className="mt-7">
                  <Markdown text={x.result} />
                </Section>
              )}
              {x.criteria.length > 0 && (
                <Section title={t("Must be true")} className="mt-7">
                  <ul className="flex flex-col gap-1.5">
                    {x.criteria.map((c, i) => (
                      <li key={i} className="flex items-start gap-2.5">
                        <StateIcon tone={x.state === "done" ? "done" : "quiet"} className="mt-0.75" />
                        {c.text}
                      </li>
                    ))}
                  </ul>
                </Section>
              )}
              {x.evidence.length > 0 && (
                <Section title={t("Proof")} className="mt-7">
                  <List>
                    {x.evidence.map((e, i) => (
                      <Row key={i} title={<span className="font-normal">{e.text}</span>} sub={e.ref} />
                    ))}
                  </List>
                </Section>
              )}
            </>
          );
        }}
      </Load>
    </Panel>
  );
}
