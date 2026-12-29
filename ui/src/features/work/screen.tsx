import { History, NotebookPen, Plus } from "lucide-react";
import { useHas } from "@/engine";
import { t } from "@/i18n";
import { Button, Empty, ErrorNote, Load, Page, Select } from "@/kit";
import { TaskQueue } from "./queue";
import { Link, useQueryValue } from "@/shell/router";
import { useAgents } from "@/features/agents/use-agents";
import { WorkOverview } from "./overview";
import { useTaskSearch } from "./task-search";
import { WorkHelpers } from "@/features/chat/helpers";
import { Sessions } from "./sessions";
import { OpenAssignment } from "./mine";
import { NewTask } from "./new-task";
import { agentName } from "@/features/agents/names";
import { useMay } from "@/shell/role";
import { SetAsideSettings } from "./set-aside";
import { SideChatList, useSideChatReader } from "./side-chat-list";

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
  const runs = useHas("runs.list");
  const maySeeRuns = useMay("runs.list");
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
          {(team.length > 1 || who) && (
            <Select
              quiet
              label={t("Whose work")}
              value={who ?? "all"}
              onChange={(v) => setWho(v === "all" ? null : v)}
              options={[
                { value: "all", label: t("Everyone") },
                ...(who && !team.some((a) => a.id === who)
                  ? [{ value: who, label: t("Agent unavailable"), disabled: true }]
                  : []),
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
      <nav
        className="flex flex-wrap items-center gap-x-5 gap-y-1 border-b border-line"
        aria-label={t("Work views")}
      >
        <span aria-current="page" className="border-b-2 border-accent pb-2 font-medium">
          {t("Workspace tasks")}
        </span>
        <Link to="/work/notes" className="inline-flex items-center gap-1.5 pb-2 text-fg2 hover:text-fg">
          <NotebookPen size={16} aria-hidden />
          {t("My notes")}
        </Link>
        {runs && maySeeRuns && (
          <Link to="/activity" className="inline-flex items-center gap-1.5 pb-2 text-fg2 hover:text-fg">
            <History size={16} aria-hidden />
            {t("Recent activity")}
          </Link>
        )}
      </nav>
      {overview && <WorkOverview page={overview} agent={agent} />}
      {controls}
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
                />
              ) : (
                <TaskQueue
                  list={list}
                  byId={byId}
                  filtered={filtered}
                  setAside={setAside}
                  archived={archived}
                />
              )
            }
          </Load>
        ))}
      {reader && showSideChats && (
        <SideChatList reader={reader} search={search} agent={agent} filter={sideFilter} byId={byId} />
      )}
      {!filtered && (
        <>
          <WorkHelpers />
          <Sessions />
        </>
      )}
      {isNew && may && <NewTask onClose={() => setNew(null)} />}
    </Page>
  );
}
