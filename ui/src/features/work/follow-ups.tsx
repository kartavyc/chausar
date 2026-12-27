import { useState } from "react";
import { ArrowLeft, ChevronRight } from "lucide-react";
import type { TaskState } from "@/contracts";
import { useHas, useOp } from "@/engine";
import { agentName } from "@/features/agents/names";
import { useAgents } from "@/features/agents/use-agents";
import { t } from "@/i18n";
import { Button, ErrorNote, StateLabel } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan } from "@/shell/role";
import { useResponsiblePeople } from "./people";
import { taskWords } from "./words";

function next(state: TaskState) {
  switch (state) {
    case "failed":
    case "stuck":
      return t("Check the problem");
    case "waiting":
      return t("See what’s missing");
    case "working":
      return t("View progress");
    case "done":
      return t("Review result");
    default:
      return t("View task");
  }
}

/** Open exactly one related task in the same panel. Leave the current chat,
 * unsent draft, search and board filters where they are. */
export function FollowUps({ id }: { id: string }) {
  const can = useCan();
  const enabled = useHas("tasks.follow_ups") && can("tasks.get") && can("tasks.follow_ups");
  const { byId } = useAgents();
  const { name } = useResponsiblePeople();
  const [offset, move] = useState(0);
  const links = useOp(
    "tasks.follow_ups",
    { id, offset },
    { enabled, topics: ["devices", "conversations", "runs"] },
  );
  if (!enabled) return null;
  if (links.error)
    return <ErrorNote className="mb-3" error={links.error} onRetry={() => void links.refetch()} />;
  if (!links.data) return null;
  const { parent_id, items, more } = links.data;
  return (
    <>
      {parent_id && (
        <Button className="mb-3" icon={ArrowLeft} size="sm" onClick={() => openPanel("task", parent_id)}>
          {t("Open original task")}
        </Button>
      )}
      {(items.length > 0 || offset > 0) && (
        <section aria-label={t("Follow-up tasks")} className="mb-5 space-y-1.5">
          <h4 className="text-sm font-semibold">{t("Follow-up tasks")}</h4>
          <ul className="divide-y divide-line rounded-lg border border-line">
            {items.map((item) => {
              const agent = byId.get(item.agent_id ?? "");
              const who = [
                item.person_key && t("Responsible · {name}", { name: name(item.person_key) }),
                item.agent_id && agentName(agent),
              ]
                .filter(Boolean)
                .join(" · ");
              return (
                <li key={item.id}>
                  <button
                    type="button"
                    className="block w-full rounded-lg px-3 py-2.5 text-left text-sm wrap-anywhere hover:bg-hover"
                    onClick={() => openPanel("task", item.id)}
                  >
                    <span className="block font-medium">{item.title}</span>
                    <span className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-xs text-fg2">
                      <StateLabel state={item.state} words={taskWords} />
                      <span>{who || t("Nobody yet")}</span>
                      <span className="ml-auto inline-flex items-center text-link">
                        {next(item.state)}
                        <ChevronRight size={14} aria-hidden />
                      </span>
                    </span>
                  </button>
                </li>
              );
            })}
          </ul>
          {(more || offset > 0) && (
            <div className="flex flex-wrap gap-2">
              <Button
                size="sm"
                disabled={links.isFetching || offset === 0}
                onClick={() => move(Math.max(0, offset - 8))}
              >
                {t("Previous tasks")}
              </Button>
              <Button
                size="sm"
                disabled={links.isFetching || !more}
                onClick={() => move(offset + items.length)}
              >
                {t("Next tasks")}
              </Button>
            </div>
          )}
        </section>
      )}
    </>
  );
}
