import type { Task } from "@/contracts";
import { useEffect } from "react";
import { useQuery } from "@tanstack/react-query";
import { opQuery, useEngine, useOp, useHas, useChosenWorkspace, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { List, Row, Section, Page, Waiting, Empty, StateLabel, date } from "@/kit";
import { openPanel } from "@/shell/panel";
import { go, Link } from "@/shell/router";
import { taskWords } from "./words";

export function useMyWork() {
  const enabled = useHas("tasks.people");
  const { data } = useOp("tasks.board", { focus: "mine" }, { enabled, topics: ["devices", "runs"] });
  return data?.tasks.filter((t) => t.state !== "stuck" && t.state !== "failed") ?? [];
}

export function MyWork({ tasks }: { tasks: Task[] }) {
  if (!tasks.length) return null;
  return (
    <Section
      className="mb-6"
      title={t("Assigned to you")}
      aside={
        <Link className="text-sm text-link hover:underline" to="/work?focus=mine">
          {t("See my tasks")}
        </Link>
      }
    >
      <List>
        {tasks.slice(0, 3).map((task) => (
          <Row
            key={task.id}
            title={task.title}
            sub={task.due_at != null ? t("Due {day}", { day: date(task.due_at) }) : undefined}
            meta={<StateLabel state={task.state} words={taskWords} />}
            onOpen={() => openPanel("task", task.id)}
          />
        ))}
      </List>
    </Section>
  );
}

/** A notification can outlive access. Never open the currently selected
 * workspace's tasks in place of the workspace that sent it. */
export function OpenAssignment({ space }: { space: string }) {
  const [, choose] = useChosenWorkspace();
  const current = useWorkspace().id;
  const spaces = useQuery({ ...opQuery(useEngine(), null, "workspaces.list", {}), refetchOnMount: "always" });
  const ok =
    spaces.isFetchedAfterMount &&
    !spaces.error &&
    spaces.data?.some((w) => w.id === space && w.state === "active");
  useEffect(() => {
    if (!ok) return;
    if (current !== space) choose(space);
    else go("/work?focus=mine", { replace: true });
  }, [current, ok, space, choose]);
  if (!spaces.isFetchedAfterMount || ok) return <Waiting />;
  return (
    <Page title={t("Work")}>
      <Empty title={t("This assignment is no longer available.")} />
    </Page>
  );
}
