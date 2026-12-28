import type { Agent, CommitCredit } from "@/contracts";
import { useAction, useHasAll, useOp, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, Section, Segmented, Waiting } from "@/kit";
import { useOwner } from "@/shell/role";

const read = "agents.commit_attribution";
const write = "agents.set_commit_attribution";

export function CommitAttribution({ agent }: { agent?: Agent }) {
  const owner = useOwner();
  const supported = useHasAll([read, write]);
  const workspace = useWorkspace();
  if (!owner || !supported || (agent && (agent.state === "archived" || agent.workspace_id !== workspace.id)))
    return null;
  return <Credit key={agent?.id ?? "server"} agentId={agent?.id} />;
}

function Credit({ agentId }: { agentId?: string }) {
  const query = useOp(read, agentId ? { agent_id: agentId } : {}, { topics: ["settings"] });
  const refresh = () => query.refetch();
  const save = useAction(write, { quiet: true, onSuccess: refresh });
  const saved = query.data;
  const disabled = query.isFetching || save.isPending || !!save.error;
  return (
    <Section title={t("Credit Chausar in Git commits")}>
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void refresh()} />
      ) : !saved || (saved.agent_id ?? undefined) !== agentId ? (
        <Waiting rows={2} />
      ) : (
        <div className="space-y-2 text-sm">
          <p className="text-fg2">
            {t(
              "Ask agents to add Chausar as a co-author when they make a commit. The author stays the same.",
            )}
          </p>
          {!agentId && (
            <p>{t("Applies across this server unless you choose differently in an agent’s preferences.")}</p>
          )}
          <Segmented<CommitCredit>
            label={agentId ? t("Credit for this agent") : t("Default credit on this server")}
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
                void refresh();
              }}
            />
          )}
        </div>
      )}
    </Section>
  );
}
