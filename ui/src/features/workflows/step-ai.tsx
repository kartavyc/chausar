import type { CheckInChoice, WorkflowDefinition } from "@/contracts";
import { useOp } from "@/engine";
import { CheckInPicker, CheckInSummary } from "@/features/routines/check-in-ai";
import { t } from "@/i18n";
import { Button, ErrorNote, Waiting } from "@/kit";
import { useOwner } from "@/shell/role";
import type { SetupProps } from "./setup";
import { kindNames } from "./words";

function choice(raw: unknown): CheckInChoice | undefined {
  if (!raw || typeof raw !== "object") return;
  const pick = raw as Partial<CheckInChoice>;
  if (
    typeof pick.provider_id !== "string" ||
    !pick.provider_id ||
    pick.provider_id === "agent" ||
    pick.effort === "usual" ||
    typeof pick.model !== "string" ||
    (pick.effort != null && typeof pick.effort !== "string") ||
    Object.keys(pick).some((k) => !["provider_id", "model", "effort"].includes(k))
  )
    return;
  return { provider_id: pick.provider_id, model: pick.model, effort: pick.effort };
}

export function hasStepAI(def: WorkflowDefinition) {
  return def.nodes?.some((n) => n.config && "step_ai" in n.config) ?? false;
}

export function needsAIReview(error: unknown) {
  return (error as { data?: { kind?: string } } | null)?.data?.kind === "workflow_ai_review";
}

export function StepAI({ step, def, names, set }: Pick<SetupProps, "step" | "def" | "names" | "set">) {
  const owner = useOwner();
  const schema = names.palette?.kinds?.find((k) => k.kind === "agent")?.schema as
    { properties?: Record<string, unknown> } | undefined;
  const starts = def.nodes.filter((n) => n.kind === "trigger");
  const eligible =
    step.kind === "agent" &&
    step.config?.conversation_id == null &&
    starts.length > 0 &&
    starts.every((n) => n.config?.on === "schedule");
  const supported = !!schema?.properties?.step_ai;
  const saved = !!step.config && "step_ai" in step.config;
  const pick = choice(step.config?.step_ai);
  const providers = useOp(
    "providers.list",
    {},
    {
      enabled: !!owner && supported && eligible,
      topics: ["providers"],
    },
  );
  if (!owner || (!saved && (!eligible || !supported))) return null;
  function update(value: CheckInChoice | null) {
    set({ step_ai: value ?? undefined });
  }
  const reset = <Button onClick={() => update(null)}>{t("Follow the agent’s AI settings")}</Button>;
  if (!supported || !eligible) {
    return (
      <div className="space-y-2">
        <p>{t("A separate AI needs an agent step outside a chat and only scheduled starts.")}</p>
        {reset}
      </div>
    );
  }
  if (providers.error)
    return (
      <>
        <ErrorNote error={providers.error} onRetry={() => void providers.refetch()} />
        {saved && reset}
      </>
    );
  if (!providers.data) return <Waiting />;
  return (
    <div className="space-y-2">
      {saved && !pick && (
        <p role="alert">{t("Choose an AI for this step again, or follow the agent’s settings.")}</p>
      )}
      <CheckInPicker
        step
        list={providers.data}
        choice={pick}
        onChange={update}
        canFollow={!saved || !!pick}
      />
      {saved && !pick && reset}
      {names.team.some((a) => a.required_ai) && (
        <p className="text-sm text-fg2">
          {t("The workspace requires one AI for all agents. It takes priority over this choice.")}
        </p>
      )}
    </div>
  );
}

export function StepAIReview({ def }: { def: WorkflowDefinition }) {
  return (
    <div className="mb-4 space-y-2">
      <p>
        {t(
          "Check which account will receive each step’s instructions and material. Steps without a choice follow their agent.",
        )}
      </p>
      <p className="text-sm text-fg2">
        {t("If the workspace requires one AI for all agents, that setting takes priority.")}
      </p>
      {def.nodes?.map((node) => {
        const pick = choice(node.config?.step_ai);
        return (
          pick && (
            <div key={node.id} className="wrap-anywhere">
              <strong>
                {node.title?.trim() || t(kindNames[node.kind])} · {node.id}
              </strong>
              <CheckInSummary choice={pick} />
              {!pick.effort && (
                <p className="text-sm text-fg2">{t("The model uses its usual thinking level.")}</p>
              )}
            </div>
          )
        );
      })}
    </div>
  );
}
