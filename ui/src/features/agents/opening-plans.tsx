import type { Agent, PlanPause } from "@/contracts";
import { useAction, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, Field, Section, Select, Switch, Waiting } from "@/kit";

const read = "agents.opening_plans";
const write = "agents.set_opening_plans";

function useOpeningAccess() {
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const supported = useHasAll([read, write]);
  const online = useStatus().state === "online";
  return supported && online && !me.error && me.data?.host_owner === true;
}

export function OpeningPlans({ agent }: { agent?: Agent }) {
  const allowed = useOpeningAccess();
  const { id } = useWorkspace();
  if (!allowed || (agent && (agent.state === "archived" || agent.workspace_id !== id))) return null;
  return (
    <Section title={t("Opening plans")}>
      <Choices key={agent?.id ?? "server"} agent={agent} />
    </Section>
  );
}

// Keep the existing quick switch on the About tab in sync with the inherited value.
export function OpeningPlanSwitch({
  agent,
  disabled,
  save,
}: {
  agent: Agent;
  disabled: boolean;
  save: (on: boolean) => void;
}) {
  const allowed = useOpeningAccess();
  if (allowed && agent.state !== "archived")
    return <Choices key={agent.id} agent={agent} quick disabled={disabled} />;
  return (
    <Switch
      label={t("Start longer work with a short plan")}
      checked={!!agent.brief_plan}
      disabled={disabled || !!agent.plan_first || agent.state === "archived"}
      hint={
        agent.plan_first
          ? t("Waiting for your approval takes priority. This choice stays saved.")
          : t("The AI decides when to show a few steps and keep going. Your usual approvals still apply.")
      }
      onChange={save}
    />
  );
}

function Choices({ agent, quick, disabled }: { agent?: Agent; quick?: boolean; disabled?: boolean }) {
  const query = useOp(read, agent ? { agent_id: agent.id } : {}, { topics: ["settings", "agents"] });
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
  if (!previous || (previous.agent_id ?? undefined) !== agent?.id) return <Waiting rows={1} />;
  const locked = disabled || query.isFetching || save.isPending;
  const approval = previous.plan_first || !!agent?.plan_first;
  const about = approval
    ? t("Waiting for your approval takes priority. This choice stays saved.")
    : t("The AI decides when to show a few steps and keep going. Your usual approvals still apply.");
  const pauses = {
    none: t("Continue right away"),
    five_seconds: t("5 seconds"),
    ten_seconds: t("10 seconds"),
  };
  const choice = previous.override_on == null ? "default" : previous.override_on ? "on" : "off";
  const change = (override_on: boolean | null) => save.mutate({ scope: "agent", previous, override_on });
  if (quick)
    return (
      <Switch
        label={t("Start longer work with a short plan")}
        checked={previous.override_on ?? previous.default_on}
        disabled={locked || approval}
        hint={about}
        onChange={change}
      />
    );
  return (
    <div className="grid gap-3 text-sm">
      {agent ? (
        <>
          <p className="text-fg2">{about}</p>
          <Field label={t("Opening plans for this agent")}>
            <Select<"default" | "on" | "off">
              disabled={locked || approval}
              value={choice}
              options={[
                {
                  value: "default",
                  label: previous.default_on ? t("Server default · On") : t("Server default · Off"),
                },
                { value: "on", label: t("On") },
                { value: "off", label: t("Off") },
              ]}
              onChange={(value) => change(value === "default" ? null : value === "on")}
            />
          </Field>
          {!approval && (previous.override_on ?? previous.default_on) && (
            <p className="text-fg2">
              {t("After the first outline · {pause}", { pause: pauses[previous.pause] })}
            </p>
          )}
        </>
      ) : (
        <>
          <p>{t("Applies across this server unless you choose differently in an agent’s preferences.")}</p>
          <Switch
            label={t("Start longer work with a short plan")}
            hint={about}
            checked={previous.default_on}
            disabled={locked}
            onChange={(enabled) => save.mutate({ scope: "server", previous, enabled, pause: previous.pause })}
          />
          <Field label={t("Reading time after the first outline")}>
            <Select<PlanPause>
              value={previous.pause}
              disabled={locked}
              options={(Object.keys(pauses) as PlanPause[]).map((value) => ({ value, label: pauses[value] }))}
              onChange={(pause) =>
                save.mutate({ scope: "server", previous, enabled: previous.default_on, pause })
              }
            />
          </Field>
          <p className="text-fg2">
            {t(
              "When an agent shows an opening plan, Chausar waits this long before replying to the agent. You can stop the work. A required approval always waits for your answer.",
            )}
          </p>
        </>
      )}
    </div>
  );
}
