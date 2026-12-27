import { useState } from "react";
import type { TaskFocus } from "@/contracts";
import { useHas, useOp } from "@/engine";
import { useQueryValue } from "@/shell/router";
import { t } from "@/i18n";
import { Button, SearchField, Select } from "@/kit";

export function useTaskSearch(agent?: string, conversation?: string) {
  const [search, setSearch] = useState("");
  const mine = useHas("tasks.people");
  const options = [
    { value: "all", label: t("All tasks") },
    ...(mine ? [{ value: "mine" as const, label: t("Mine") }] : []),
    { value: "open", label: t("Open tasks") },
    { value: "overdue", label: t("Overdue") },
    { value: "needs_help", label: t("Needs your help") },
    { value: "unassigned", label: t("Unassigned") },
    { value: "finished", label: conversation ? t("Finished") : t("Finished or dropped") },
  ] satisfies { value: TaskFocus; label: string }[];
  const [filter, setFilter] = useQueryValue("focus");
  const [inChat, setInChat] = useState<TaskFocus>("all");
  const focus = conversation ? inChat : (options.find(({ value }) => value === filter)?.value ?? "all");
  const [page, go] = useState({ agent, conversation, offset: 0 });
  const offset = page.agent === agent && page.conversation === conversation ? page.offset : 0;
  const move = (next: number) => go({ agent, conversation, offset: next });
  const tasks = useOp(
    "tasks.board",
    { agent_id: agent, conversation_id: conversation, focus, search, offset },
    { topics: ["agents", "runs", "devices"] },
  );
  const results = tasks.data;
  const filtered = !!(search || agent || focus !== "all" || offset);
  return {
    tasks,
    filtered,
    overview: !search && focus === "all" && !offset && tasks.isSuccess ? results : undefined,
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
          placeholder={t("Search tasks, results or agents")}
        />
        <Select
          label={t("Task status")}
          value={focus}
          options={options}
          onChange={(v) => {
            move(0);
            if (conversation) setInChat(v as TaskFocus);
            else setFilter(v === "all" ? null : v);
          }}
        />
      </div>
    ),
    pager: (offset > 0 || results?.more) && (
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
