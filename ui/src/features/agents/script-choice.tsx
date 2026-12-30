import type { Agent } from "@/contracts";
import { useAction, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, Field, Section, Select, Waiting } from "@/kit";

const read = "agents.script_access";
const write = "agents.set_script_access";
type Choice = "default" | "on" | "off";
type Setting = {
  agent_id?: string | null;
  choice: Choice;
  effective_on: boolean;
  default_on: boolean;
  revision: string;
};
type ScriptOperations = {
  [read]: { input: { agent_id?: string | null }; output: Setting };
  [write]: { input: { previous: Setting; choice: Choice }; output: Setting };
};

declare module "@/contracts" {
  interface Ops extends ScriptOperations {}
}

export function ScriptChoice({ agent }: { agent?: Agent }) {
  const supported = useHasAll([read, write]);
  const online = useStatus().state === "online";
  const workspace = useWorkspace();
  const eligible = !agent || (agent.state !== "archived" && agent.workspace_id === workspace.id);
  const enabled = supported && online && eligible;
  const me = useOp("people.me", {}, { enabled, topics: ["devices", "workspaces"] });
  if (!enabled || me.error || me.data?.host_owner !== true) return null;
  return agent ? (
    <Editor key={agent.id} agentId={agent.id} />
  ) : (
    <Section title={t("Local scripts")}>
      <Editor />
    </Section>
  );
}

function Editor({ agentId }: { agentId?: string }) {
  const query = useOp(read, agentId ? { agent_id: agentId } : {}, { topics: ["settings", "agents"] });
  const save = useAction(write, { quiet: true, onSuccess: () => query.refetch() });
  const previous = query.data;
  const error = save.error ?? query.error;
  if (error)
    return (
      <ErrorNote
        error={error}
        onRetry={() => {
          save.reset();
          void query.refetch();
        }}
      />
    );
  if (!previous || (previous.agent_id ?? undefined) !== agentId) return <Waiting rows={1} />;
  const disabled = query.isFetching || save.isPending;
  return (
    <div className="grid gap-2 text-sm">
      {!agentId && (
        <p>{t("Applies across this server unless you choose differently in an agent’s preferences.")}</p>
      )}
      <Field
        label={agentId ? t("Local scripts for this agent") : t("Local scripts by default on this server")}
      >
        <Select<Choice>
          disabled={disabled}
          value={previous.choice}
          options={[
            ...(agentId
              ? [
                  {
                    value: "default" as const,
                    label: previous.default_on ? t("Server default · On") : t("Server default · Off"),
                  },
                ]
              : []),
            { value: "on", label: t("On") },
            { value: "off", label: t("Off") },
          ]}
          onChange={(choice) => {
            if (!disabled && previous.choice !== choice) save.mutate({ previous, choice });
          }}
        />
      </Field>
      <p className="text-fg2">
        {t(
          "Off stops script tasks and blocks client keys, local routine requests and routine check scripts for affected agents. Ordinary chats stay available.",
        )}
      </p>
      <p className="text-fg2">
        {t(
          "Turning this on lets existing keys and approved scripts work again. Permissions, approvals and request limits still apply.",
        )}
      </p>
    </div>
  );
}
