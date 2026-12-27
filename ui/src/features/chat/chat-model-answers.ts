import type { Message, Run } from "@/contracts";

// A run's choice can change during fallback. Only attribute the final recorded
// answer, never a partial turn, the current chat preference or a timer.
export function recentAnswers(chat: string, messages: Message[], runs: Run[]) {
  const byId = new Map(runs.filter((r) => r.conversation_id === chat).map((r) => [r.id, r]));
  const seen = new Set<string>();
  const answers = messages.flatMap((m) => {
    if (m.conversation_id !== chat || m.sender.kind !== "agent" || !m.run_id || seen.has(m.run_id)) return [];
    const run = byId.get(m.run_id);
    if (!run || run.agent_id !== m.sender.agent_id || run.state !== "done") return [];
    seen.add(run.id);
    const { provider, model } = m.provenance ?? {};
    if (!provider || m.state !== "complete") return [];
    const tried = run.choice.provider_id === provider && !run.tried.includes(provider) ? run.tried : [];
    return [{ run, provider, model, tried }];
  });
  return answers.slice(0, 6).map((answer, i) => {
    const prior = answers.slice(i + 1).find((a) => a.run.agent_id === answer.run.agent_id);
    const returned =
      !answer.run.tried.length &&
      prior?.tried[0] === answer.provider &&
      prior.run.ended_at != null &&
      prior.run.ended_at <= answer.run.created_at;
    return { ...answer, returned };
  });
}
