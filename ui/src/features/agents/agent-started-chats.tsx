import type { Agent } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, Section, Segmented, Waiting } from "@/kit";
import { useOwner } from "@/shell/role";

const read = "agents.agent_started_chats";
const write = "agents.set_agent_started_chats";

type Choice = "default" | "on" | "off";
type Setting = { agent_id?: string | null; default_on: boolean; choice: Choice; revision: string };
type AgentStartedChatOperations = {
  [read]: { input: { agent_id?: string | null }; output: Setting };
  [write]: { input: { previous: Setting; choice: Choice }; output: Setting };
};

declare module "@/contracts" {
  interface Ops extends AgentStartedChatOperations {}
}

export function AgentStartedChats({ agent }: { agent?: Agent }) {
  const owner = useOwner();
  const supported = useHasAll([read, write]);
  const { id: workspace } = useWorkspace();
  if (!owner || !supported || (agent && (agent.state === "archived" || agent.workspace_id !== workspace)))
    return null;
  return <Choices key={agent?.id ?? "server"} agentId={agent?.id} />;
}

function Choices({ agentId }: { agentId?: string }) {
  const query = useOp(read, agentId ? { agent_id: agentId } : {}, { topics: ["settings"] });
  const save = useAction(write, { quiet: true, onSuccess: () => query.refetch() });
  const saved = query.data;
  const disabled = query.isFetching || save.isPending || !!save.error;
  return (
    <Section title={t("Agent-started chats")}>
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : !saved || (saved.agent_id ?? undefined) !== agentId ? (
        <Waiting />
      ) : (
        <div className="space-y-2 text-sm">
          <p className="text-fg2">
            {t(
              "Let agents ask to start fresh after a reply in a long direct chat. Earlier messages stay visible.",
            )}
          </p>
          {!agentId && (
            <p>{t("Applies across this server unless you choose differently in an agent’s preferences.")}</p>
          )}
          <Segmented<Choice>
            label={agentId ? t("Fresh chats for this agent") : t("Fresh chats by default on this server")}
            value={saved.choice}
            onChange={(choice) => {
              if (!disabled && choice !== saved.choice) save.mutate({ previous: saved, choice });
            }}
            options={[
              ...(agentId
                ? [
                    {
                      value: "default" as const,
                      label: saved.default_on ? t("Server default · On") : t("Server default · Off"),
                      disabled,
                    },
                  ]
                : []),
              { value: "on", label: t("On"), disabled },
              { value: "off", label: t("Off"), disabled },
            ]}
          />
          {save.error && (
            <ErrorNote
              error={save.error}
              onRetry={() => {
                save.reset();
                void query.refetch();
              }}
            />
          )}
        </div>
      )}
    </Section>
  );
}
