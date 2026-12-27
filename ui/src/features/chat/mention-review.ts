import type { Agent } from "@/contracts";
import { asError, EngineError, type useCall } from "@/engine";
import { agentName } from "@/features/agents/names";
import { t } from "@/i18n";
import { agentAccess, may } from "@/shell/role";
import type { AgentMention } from "./composer-tokens";

type Profile = Pick<Agent, "id" | "name" | "lead" | "state" | "hidden" | "workspace_id">;
type MentionProblem = "unavailable" | "access" | "renamed";

export function reviewedMention(agent: Profile): AgentMention {
  return { id: agent.id, label: agentName(agent), name: agent.name };
}

export function mentionProblem(
  mention: AgentMention,
  agent: Profile | undefined,
  workspace: string,
  chat: boolean,
): MentionProblem | undefined {
  if (
    !agent ||
    agent.id !== mention.id ||
    agent.workspace_id !== workspace ||
    agent.hidden ||
    agent.state !== "active"
  )
    return "unavailable";
  if (!chat) return "access";
  // Older drafts only stored the display label. Newly selected mentions compare the actual name,
  // so changing the interface language cannot make an unchanged agent look renamed.
  if (mention.name === undefined ? mention.label !== agentName(agent) : mention.name !== agent.name)
    return "renamed";
}

export function mentionFeedback(problem: MentionProblem, name: string) {
  switch (problem) {
    case "unavailable":
      return t("A mentioned agent is unavailable here. Remove that mention to continue.");
    case "access":
      return t("You can no longer message this agent. Remove the mention to continue.");
    case "renamed":
      return t("This agent is now named {name}. Review the mention before sending.", { name });
  }
}

/** Refresh the exact reviewed IDs after preparing attachments. The send operation still
 * checks recipient IDs, the ordered roster and access when it accepts the message. */
export async function reviewAgentMentions(
  call: ReturnType<typeof useCall>,
  workspace: string,
  mentions: readonly AgentMention[] | undefined,
) {
  if (!mentions?.length) return;
  const [me, agents] = await Promise.all([
    call("people.me", {}),
    Promise.all(
      mentions.map(({ id }) =>
        call("agents.get", { id }).catch((error: unknown) => {
          const code = asError(error).code;
          if (code === "not_found" || code === "denied") return undefined;
          throw error;
        }),
      ),
    ),
  ]).catch(() => {
    throw new EngineError({ code: "unavailable", message: t("Couldn’t check agent mentions. Try again.") });
  });
  for (const [index, mention] of mentions.entries()) {
    const agent = agents[index];
    const problem = mentionProblem(
      mention,
      agent,
      workspace,
      may(me, "messages.send") && agentAccess(me, [mention.id], "chat"),
    );
    if (problem)
      throw new EngineError({ code: "conflict", message: mentionFeedback(problem, agentName(agent)) });
  }
}
