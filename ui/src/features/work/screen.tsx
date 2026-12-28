import { NotebookPen, Plus } from "lucide-react";
import { useState } from "react";
import { type Task, type TaskState } from "@/engine";
import { t } from "@/i18n";
import {
  Avatar,
  Button,
  Empty,
  ErrorNote,
  List,
  Load,
  Page,
  Row,
  Section,
  Select,
  StateLabel,
  Time,
  cx,
  date,
} from "@/kit";
import { openPanel } from "@/shell/panel";
import { Link, usePlace, useQueryValue } from "@/shell/router";
import { Face, useAgents } from "@/features/agents/use-agents";
import { WorkOverview } from "./overview";
import { useTaskSearch } from "./task-search";
import { WorkHelpers } from "@/features/chat/helpers";
import { Sessions } from "./sessions";
import { OpenAssignment } from "./mine";
import { useResponsiblePeople } from "./people";
import { NewTask } from "./new-task";
import { taskProblem, taskWords } from "./words";
import { agentName } from "@/features/agents/names";
import { useMay } from "@/shell/role";
import { SetAsideSettings } from "./set-aside";
import { SideChatList, useSideChatReader } from "./side-chat-list";

const groups: { title: string; states: TaskState[]; few?: number }[] = [
  { title: "Needs your help", states: ["stuck", "failed"] },
  { title: "Being done", states: ["working"] },
  { title: "To do", states: ["todo", "waiting"] },
  { title: "Finished", states: ["done", "cancelled"], few: 8 },
];
/** Everything there is to do, by where it stands. */
export default function Work() {
  const [space] = useQueryValue("assigned_space");
  return space ? <OpenAssignment space={space} /> : <Board />;
}
function Board() {
  const { team, byId } = useAgents();
  const [who, setWho] = useQueryValue("who");
  const [isNew, setNew] = useQueryValue("new");
  const may = useMay("tasks.create");
  const reader = useSideChatReader();
  const agent = who ?? undefined;
  const {
    tasks,
    filtered,
    controls,
    pager,
    overview,
    setAside,
    archived,
    search,
    showTasks,
    showSideChats,
    sideFilter,
  } = useTaskSearch(agent, undefined, !!reader);
  return (
    <Page
      title={t("Work")}
      actions={
        <>
          <SetAsideSettings />
          {team.length > 1 && (
            <Select
              quiet
              label={t("Whose work")}
              value={who ?? "all"}
              onChange={(v) => setWho(v === "all" ? null : v)}
              options={[
                { value: "all", label: t("Everyone") },
                ...team.map((a) => ({ value: a.id, label: agentName(a) })),
              ]}
            />
          )}
          {may && (
            <Button kind="primary" icon={Plus} onClick={() => setNew("1")}>
              {t("New task")}
            </Button>
          )}
        </>
      }
    >
      <nav className="flex items-center gap-5 border-b border-line" aria-label={t("Work views")}>
        <span aria-current="page" className="border-b-2 border-accent pb-2 font-medium">
          {t("Workspace tasks")}
        </span>
        <Link to="/work/notes" className="inline-flex items-center gap-1.5 pb-2 text-fg2 hover:text-fg">
          <NotebookPen size={16} aria-hidden />
          {t("My notes")}
        </Link>
      </nav>
      {overview && <WorkOverview page={overview} agent={agent} />}
      {controls}
      {!filtered && (
        <>
          <WorkHelpers />
          <Sessions />
        </>
      )}
      {reader && showSideChats && (
        <SideChatList reader={reader} search={search} agent={agent} filter={sideFilter} byId={byId} />
      )}
      {pager}
      {showTasks &&
        (tasks.error ? (
          <ErrorNote error={tasks.error} onRetry={() => void tasks.refetch()} />
        ) : (
          <Load query={tasks}>
            {({ tasks: list }) =>
              list.length === 0 ? (
                <Empty
                  title={
                    setAside
                      ? t("No matching set-aside tasks")
                      : archived
                        ? t("No matching archived tasks")
                        : filtered
                          ? t("No matching tasks")
                          : t("No tasks yet")
                  }
                  action={
                    !filtered &&
                    may && <Button onClick={() => setNew("1")}>{t("Give someone a task")}</Button>
                  }
                />
              ) : setAside ? (
                <Group key="set_aside" title={t("Set-aside tasks")} list={list} byId={byId} />
              ) : archived ? (
                <Group key="archived" title={t("Archived tasks")} list={list} byId={byId} />
              ) : (
                groups.map((g) => {
                  const here = list.filter((x) => g.states.includes(x.state));
                  return here.length ? (
                    <Group
                      key={g.title}
                      title={
                        g.title === "Finished" && here.some((x) => x.state === "cancelled")
                          ? t("Finished or dropped")
                          : t(g.title)
                      }
                      list={here}
                      few={filtered ? undefined : g.few}
                      byId={byId}
                    />
                  ) : null;
                })
              )
            }
          </Load>
        ))}
      {isNew && may && <NewTask onClose={() => setNew(null)} />}
    </Page>
  );
}

function Group({
  title,
  list,
  few = 100,
  byId,
}: {
  title: string;
  list: Task[];
  few?: number;
  byId: ReturnType<typeof useAgents>["byId"];
}) {
  const [all, setAll] = useState(false);
  const { name } = useResponsiblePeople();
  const { query } = usePlace();
  const open = query.get("panel");
  return (
    <Section title={title} aside={<span className="nums">{list.length}</span>}>
      <List>
        {(all ? list : list.slice(0, few)).map((x) => {
          const agent = byId.get(x.agent_id ?? "");
          const person = x.responsibility?.person_key;
          const details = [
            person && t("Responsible · {name}", { name: name(person) }),
            agent && agentName(agent),
            x.problem && taskProblem(x.problem),
          ]
            .filter(Boolean)
            .join(" · ");
          const over = x.state === "done" || x.state === "cancelled";
          return (
            <Row
              key={x.id}
              stack
              selected={open === `task:${x.id}`}
              lead={
                agent ? (
                  <Face agent={agent} />
                ) : person ? (
                  <Avatar name={name(person)} />
                ) : (
                  <Avatar name="" className="border border-dashed border-line-strong bg-transparent" />
                )
              }
              title={<span className={cx(over && "text-fg2")}>{x.title}</span>}
              sub={details || t("Nobody has it yet")}
              meta={
                <>
                  <StateLabel state={x.state} words={taskWords} />
                  {over ? (
                    <Time at={x.ended_at ?? x.updated_at} />
                  ) : x.due_at ? (
                    <span className={cx(x.overdue && "font-medium text-fail")}>
                      {x.overdue
                        ? t("Was due {day}", { day: date(x.due_at) })
                        : t("Due {day}", { day: date(x.due_at) })}
                    </span>
                  ) : null}
                </>
              }
              onOpen={() => openPanel("task", x.id)}
            />
          );
        })}
      </List>
      {!all && list.length > few && (
        <Button kind="ghost" size="sm" className="mt-1" onClick={() => setAll(true)}>
          {t("Show all {n}", { n: list.length })}
        </Button>
      )}
    </Section>
  );
}
