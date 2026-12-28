import { useState } from "react";
import type { TaskFocus } from "@/contracts";
import { useHas, useOp } from "@/engine";
import { useQueryValue } from "@/shell/router";
import { t } from "@/i18n";
import { Button, SearchField, Select } from "@/kit";
import { isSideChatFilter, sideChatFilters, type SideChatFilter } from "./side-chat-data";

type TaskViewFocus = TaskFocus | "set_aside" | "archived";
type WorkFocus = TaskViewFocus | "tasks" | SideChatFilter;

export function useTaskSearch(agent?: string, conversation?: string, includeSideChats = false) {
  const [search, setSearch] = useState("");
  const mine = useHas("tasks.people");
  const canViewSetAside = useHas("tasks.restore_set_aside");
  const canViewArchive = useHas("tasks.archive");
  const options = [
    { value: "all", label: t(includeSideChats ? "Tasks and side chats" : "All tasks") },
    ...(includeSideChats ? [{ value: "tasks" as const, label: t("All tasks") }] : []),
    ...(mine ? [{ value: "mine" as const, label: t("Mine") }] : []),
    { value: "open", label: t("Open tasks") },
    { value: "overdue", label: t("Overdue") },
    { value: "needs_help", label: t("Needs your help") },
    { value: "unassigned", label: t("Unassigned") },
    { value: "finished", label: conversation ? t("Finished") : t("Finished or dropped") },
    ...(!conversation && canViewSetAside
      ? [{ value: "set_aside" as const, label: t("Set-aside tasks") }]
      : []),
    ...(canViewArchive ? [{ value: "archived" as const, label: t("Archived tasks") }] : []),
    ...(includeSideChats
      ? (Object.keys(sideChatFilters) as SideChatFilter[]).map((value) => ({
          value,
          label: t(sideChatFilters[value]),
        }))
      : []),
  ] satisfies { value: WorkFocus; label: string }[];
  const [filter, setFilter] = useQueryValue("focus");
  const [inChat, setInChat] = useState<WorkFocus>("all");
  const focus = conversation ? inChat : (options.find(({ value }) => value === filter)?.value ?? "all");
  const sideFilter: SideChatFilter | "all" = isSideChatFilter(focus) ? focus : "all";
  const showTasks = sideFilter === "all";
  const setAside = focus === "set_aside";
  const archived = focus === "archived";
  const taskFocus = isSideChatFilter(focus) || focus === "tasks" || setAside || archived ? "all" : focus;
  const [page, go] = useState({ agent, conversation, focus, offset: 0 });
  const offset =
    page.agent === agent && page.conversation === conversation && page.focus === focus ? page.offset : 0;
  const move = (next: number) => go({ agent, conversation, focus, offset: next });
  const tasks = useOp(
    "tasks.board",
    {
      agent_id: agent,
      conversation_id: conversation,
      focus: taskFocus,
      search,
      offset,
      ...(setAside ? { set_aside: true } : {}),
      ...(archived ? { archived: true } : {}),
    },
    { enabled: showTasks, topics: ["agents", "runs", "devices", "workspaces", "privacy"] },
  );
  const results = tasks.data;
  const filtered = !!(search || agent || focus !== "all" || offset);
  return {
    tasks,
    search,
    showTasks,
    showSideChats: includeSideChats && (focus === "all" || !showTasks),
    sideFilter,
    setAside,
    archived,
    filtered,
    overview:
      !search && (focus === "all" || focus === "tasks") && !offset && tasks.isSuccess ? results : undefined,
    controls: (
      <div
        className={
          conversation
            ? "my-3 flex flex-wrap items-center gap-2"
            : "my-3 grid grid-cols-[minmax(0,1fr)_minmax(9rem,auto)] items-center gap-2 narrow:grid-cols-1"
        }
      >
        <SearchField
          className="min-w-36 flex-1"
          value={search}
          onChange={(v) => {
            move(0);
            setSearch(v);
          }}
          placeholder={t(
            includeSideChats ? "Search tasks, side chats or agents" : "Search tasks, results or agents",
          )}
        />
        <Select
          label={t(includeSideChats ? "Work filter" : "Task status")}
          value={focus}
          options={options}
          onChange={(v) => {
            go({ agent, conversation, focus: v, offset: 0 });
            if (conversation) setInChat(v);
            else setFilter(v === "all" ? null : v);
          }}
        />
      </div>
    ),
    pager: showTasks && (offset > 0 || results?.more) && (
      <div className="my-3 flex flex-wrap items-center gap-2 text-sm text-mute">
        <Button
          size="sm"
          disabled={!offset || tasks.isFetching}
          onClick={() => move(Math.max(0, offset - 50))}
        >
          {t("Previous tasks")}
        </Button>
        <span role="status" className="nums">
          {t("Page {n}", { n: offset / 50 + 1 })}
        </span>
        <Button size="sm" disabled={!results?.more || tasks.isFetching} onClick={() => move(offset + 50)}>
          {t("Next tasks")}
        </Button>
      </div>
    ),
  };
}
