import { useState } from "react";
import type { Agent, Task } from "@/contracts";
import { useHas, useWorkspace } from "@/engine";
import { agentName, cleanText } from "@/features/agents/names";
import { Face } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Avatar, Button, List, Row, Section, StateLabel, Time, cx, date } from "@/kit";
import { canOpen, openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";
import { usePlace } from "@/shell/router";
import { useResponsiblePeople } from "./people";
import { needsActionReview, taskProblem, taskStep, taskWords } from "./words";

// Keep the board's priority order inside each section. One task belongs to one section.
function section(task: Task) {
  if (task.state === "done" || task.state === "cancelled") return "finished";
  if (needsActionReview(task) || task.state === "stuck" || task.state === "failed") return "help";
  return task.overdue ? "overdue" : task.state;
}

export function TaskQueue({
  list,
  byId,
  filtered,
  setAside,
  archived,
}: {
  list: Task[];
  byId: ReadonlyMap<string, Agent>;
  filtered: boolean;
  setAside: boolean;
  archived: boolean;
}) {
  const workspace = useWorkspace().id;
  const { name } = useResponsiblePeople();
  const { query } = usePlace();
  const [all, showAll] = useState(false);
  const mayRead = useMay("tasks.get");
  const linked = useHas("tasks.get") && mayRead && canOpen("task");
  const mayReview = useMay("runs.get");
  const tasks = list.filter((x) => x.workspace_id === workspace);
  const groups = Map.groupBy(tasks, (x) => (archived ? "archive" : setAside ? "aside" : section(x)));
  const labels = {
    help: t("Needs your help"),
    overdue: t("Overdue"),
    todo: t("To do"),
    working: t("Being done"),
    waiting: t("Waiting for another task"),
    finished: groups.get("finished")?.some((x) => x.state === "cancelled")
      ? t("Finished or dropped")
      : t("Finished"),
    archive: t("Archived tasks"),
    aside: t("Set-aside tasks"),
  };
  return (
    <>
      {Object.entries(labels).map(([key, title]) => {
        const items = groups.get(key as keyof typeof labels);
        if (!items) return null;
        const short = key === "finished" && !filtered && !all && items.length > 8;
        return (
          <Section
            key={key}
            title={title}
            className="mb-6"
            aside={<span className="nums">{items.length}</span>}
          >
            <List>
              {(short ? items.slice(0, 8) : items).map((x) => {
                const assigned = byId.get(x.agent_id ?? "");
                const agent = assigned?.workspace_id === workspace ? assigned : undefined;
                const person = x.responsibility?.person_key;
                const over = x.state === "done" || x.state === "cancelled";
                const who = [
                  person && t("Responsible · {name}", { name: cleanText(name(person)) }),
                  x.agent_id && agentName(agent, { always: !!person }),
                ]
                  .filter(Boolean)
                  .join(" · ");
                const step =
                  archived || setAside
                    ? t("View task")
                    : needsActionReview(x) && x.run_id && mayReview
                      ? t("Review the last attempt")
                      : x.waiting_for?.length
                        ? t("See what’s missing")
                        : taskStep(x.state);
                return (
                  <Row
                    key={x.id}
                    stack
                    selected={query.get("panel") === `task:${x.id}`}
                    lead={
                      agent ? <Face agent={agent} /> : person ? <Avatar name={name(person)} /> : undefined
                    }
                    title={
                      <bdi className={cx("whitespace-normal wrap-anywhere", over && "text-fg2")}>
                        {cleanText(x.title) || t("Task")}
                      </bdi>
                    }
                    sub={
                      <span className="block whitespace-normal wrap-anywhere">
                        <bdi>{who || t("Unassigned")}</bdi>
                        {" · "}
                        {over ? (
                          <Time at={x.ended_at ?? x.updated_at} />
                        ) : x.due_at != null ? (
                          <span className={cx(x.overdue && "font-medium text-fail")}>
                            {x.overdue
                              ? t("Was due {day}", { day: date(x.due_at) })
                              : t("Due {day}", { day: date(x.due_at) })}
                          </span>
                        ) : (
                          <>
                            {t("Updated")} <Time at={x.updated_at} />
                          </>
                        )}
                        {!over && x.problem && (
                          <bdi className="line-clamp-2">{taskProblem(cleanText(x.problem))}</bdi>
                        )}
                      </span>
                    }
                    meta={
                      <span className="flex flex-col flex-wrap items-end gap-x-3 gap-y-1 narrow:flex-row narrow:items-center">
                        <StateLabel state={x.state} words={taskWords} />
                        {linked && <span className="text-link">{step}</span>}
                      </span>
                    }
                    onOpen={linked ? () => openPanel("task", x.id) : undefined}
                  />
                );
              })}
            </List>
            {short && (
              <Button kind="ghost" size="sm" className="mt-1" onClick={() => showAll(true)}>
                {t("Show all {n}", { n: items.length })}
              </Button>
            )}
          </Section>
        );
      })}
    </>
  );
}
