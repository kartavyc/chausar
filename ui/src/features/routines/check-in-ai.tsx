import type { CheckInChoice, Effort } from "@/contracts";
import { type Provider, useOp, useOperations } from "@/engine";
import { works } from "@/features/ai/ask";
import { useModelList } from "@/features/ai/model-list";
import { t } from "@/i18n";
import { Field, Select } from "@/kit";
import { useOwner } from "@/shell/role";

// Older servers can save a routine but cannot apply an account override.
export function useCheckInAi() {
  const schema = useOperations().data?.get("routines.save")?.input_schema as
    { $defs?: Record<string, unknown> } | undefined;
  return !!schema?.$defs?.CheckInChoice;
}

type Pick = CheckInChoice | null | undefined;
const levels: Record<Effort, string> = {
  minimal: "Hardly any",
  low: "A little",
  medium: "Normal",
  high: "A lot",
  max: "As much as it can",
};
const account = (p: Provider) => [p.name, p.account].filter(Boolean).join(" · ");
export const eligible = (p: Provider) => works(p) && p.models.length > 0;

export function supports(list: Provider[], pick: Pick) {
  if (!pick) return true;
  const p = list.find((x) => x.id === pick.provider_id && eligible(x));
  const model = p?.models.find((m) => m.id === pick.model);
  return !!model && (pick.effort == null || !!model.efforts?.some((e) => e === pick.effort));
}

/** This is the next check's preference. Past results belong to the individual runs. */
export function CheckInSummary({ choice }: { choice: Pick }) {
  const owner = useOwner();
  const providers = useOp("providers.list", {}, { enabled: !!owner && !!choice, topics: ["providers"] });
  if (!owner) return null;
  const p = providers.data?.find((x) => x.id === choice?.provider_id);
  const model = p?.models.find((m) => m.id === choice?.model);
  const level = model?.efforts?.find((e) => e === choice?.effort);
  const text = choice
    ? [
        p ? account(p) : choice.provider_id,
        model?.name || choice.model,
        level && t("Thinking · {level}", { level: t(levels[level]) }),
        providers.data && !supports(providers.data, choice) && t("Unavailable"),
      ]
        .filter(Boolean)
        .join(" · ")
    : t("Follow the agent’s AI settings");
  return <p className="mt-1 wrap-anywhere text-sm text-fg2">{text}</p>;
}

export function CheckInPicker({
  list,
  choice,
  onChange,
  canFollow = true,
  step = false,
}: {
  list: Provider[];
  choice: Pick;
  onChange: (pick: CheckInChoice | null) => void;
  canFollow?: boolean;
  step?: boolean;
}) {
  const available = list.filter(eligible);
  const p = available.find((x) => x.id === choice?.provider_id);
  const models = useModelList(p, choice?.model);
  const model = models.find((m) => m.id === choice?.model);
  const efforts = model?.efforts ?? [];
  const invalid = choice ? !supports(list, choice) : !canFollow;
  return (
    <div className="space-y-2">
      <div className="flex flex-wrap gap-3">
        <Field label={step ? t("AI for this step") : t("AI for this check-in")} className="min-w-44 flex-1">
          <Select
            value={choice?.provider_id ?? (step && !canFollow ? "" : "agent")}
            onChange={(id) => {
              const next = available.find((x) => x.id === id);
              if (next) {
                const first =
                  next.models.find((m) => m.is_default) ??
                  (next.models.length === 1 ? next.models[0] : undefined);
                onChange({ provider_id: next.id, model: first?.id ?? "" });
              } else if (id === "agent") onChange(null);
            }}
            options={[
              { value: "agent", label: t("Follow the agent’s AI settings"), disabled: !canFollow },
              ...(choice && !p
                ? [{ value: choice.provider_id, label: t("Unavailable"), disabled: true }]
                : []),
              ...available.map((x) => ({ value: x.id, label: account(x) })),
            ]}
          />
        </Field>
        {p && choice && (
          <Field label={t("Model")} className="min-w-44 flex-1">
            <Select
              value={choice.model}
              onChange={(id) => onChange({ provider_id: p.id, model: id })}
              options={[
                ...(!model && choice.model
                  ? [
                      {
                        value: choice.model,
                        label: t("{model} (not listed)", { model: choice.model }),
                        disabled: true,
                      },
                    ]
                  : []),
                ...models.map((m) => ({ value: m.id, label: m.name || m.id })),
              ]}
            />
          </Field>
        )}
        {model && choice && (efforts.length > 0 || choice.effort) && (
          <Field label={t("How much it thinks")} className="min-w-36 flex-1">
            <Select
              value={choice.effort ?? "usual"}
              onChange={(level) => onChange({ ...choice, effort: level === "usual" ? null : level })}
              options={[
                { value: "usual", label: t("Its usual") },
                ...(invalid && choice.effort
                  ? [{ value: choice.effort, label: t("Unavailable"), disabled: true }]
                  : []),
                ...efforts.map((e) => ({ value: e, label: t(levels[e]) })),
              ]}
            />
          </Field>
        )}
      </div>
      <p className="text-sm text-fg2" aria-live="polite">
        {choice && !choice.model
          ? t("Choose a model first")
          : invalid
            ? t("This choice is unavailable. Choose a connected account and a listed model.")
            : step
              ? choice
                ? t("Only this step uses this choice. It won’t switch to a backup account.")
                : t("This step follows the agent’s AI settings. Other chats stay the same.")
              : choice
                ? t(
                    "Only this check-in uses this choice. If the account stops working, the check-in won’t switch accounts.",
                  )
                : t("Each check uses the agent’s AI settings when it starts. Other chats stay the same.")}
      </p>
    </div>
  );
}
