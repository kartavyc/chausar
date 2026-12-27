import type { Agent, Task, TaskHandoff } from "@/contracts";
import { useOp } from "@/engine";
import { useAgents } from "@/features/agents/use-agents";

/** The person is acting on this attempt, even if another device changes the task. */
export function taskSnapshot(task: Task) {
  return {
    expected_update: task.updated_at,
    expected_responsibility: task.responsibility?.revision,
    expected_run: task.run_id,
    expected_state: task.state,
    expected_agent: task.agent_id,
    expected_attempts: task.attempts,
  };
}

export function taskReview(task: Task, agent?: Agent): TaskHandoff {
  return {
    id: task.id,
    ...taskSnapshot(task),
    agent_id: agent?.id,
    expected_agent_update: agent?.updated_at,
  };
}

/** Only the current members of the original chat can take the task. */
export function useTaskTeam(task?: Task) {
  const { team, byId } = useAgents();
  const room = task?.about?.type === "conversation" ? task.about.id : undefined;
  const chat = useOp(
    "conversations.get",
    { id: room ?? "" },
    { enabled: !!room, topics: ["conversation_agents"] },
  );
  const available = team.filter(
    (a) =>
      a.state === "active" &&
      (!room || (chat.data?.state !== "archived" && chat.data?.agent_ids.includes(a.id))),
  );
  const current = byId.get(task?.agent_id ?? "");
  const eligible = available.some((a) => a.id === task?.agent_id);
  return { room, source: room && chat.data?.id === room ? room : undefined, available, current, eligible };
}
