import type { Choice, EnableReviews, ReadReviews, ReviewStatus } from "@/contracts";
import { useOp } from "@/engine";
import { namedModel } from "@/features/agents/required-ai";
import { works } from "@/features/ai/ask";
import { choiceLabels } from "@/features/ai/catalogue";
import { ReviewCost, type PricedReview } from "@/features/ai/review-cost";
import { ModelPick } from "@/features/ai/model-pick";
import { useProviders } from "@/features/ai/use-providers";
import { t } from "@/i18n";
import { Checkbox, ErrorNote, Field, Select } from "@/kit";

// Older engines have none of these, and refuse them. Only send them once the status has `memory_ai`.
export type MemoryAiStatus = {
  choice?: Choice | null;
  needs_consent: boolean;
  lower_cost?: boolean;
  selection?: PricedReview | null;
};
export type WithMemoryAi = ReviewStatus & { memory_ai?: MemoryAiStatus };
export type AskMemoryAi = ReadReviews & { memory_ai?: Choice; lower_cost?: boolean };
export type AllowMemoryAi = EnableReviews & {
  memory_ai?: { choice: Choice; seen: string; lower_cost?: boolean };
};

/** The owner's separate AI for automatic memory reviews. An empty choice keeps the agent's own. */
export function MemoryReviewAi({
  value,
  automatic,
  onAutomatic,
  checking,
  selection,
  onChange,
}: {
  value: Choice;
  automatic: boolean;
  onAutomatic?: (on: boolean) => void;
  checking: boolean;
  selection?: PricedReview | null;
  onChange: (choice: Choice) => void;
}) {
  const { query, list } = useProviders();
  const usual = useOp("providers.choices", {}, { topics: ["providers"] }).data?.default;
  const ready = list.filter(works);
  const labels = choiceLabels(ready);
  return (
    <fieldset className="grid gap-2">
      <legend className="mb-2 font-medium">{t("AI for memory reviews")}</legend>
      {onAutomatic && (
        <Checkbox
          checked={automatic}
          onChange={onAutomatic}
          label={t("Choose a lower-cost model automatically")}
        />
      )}
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : automatic ? (
        <Field label={t("Compare models on this account only")}>
          <Select
            label={t("Compare models on this account only")}
            placeholder={t("Choose an account")}
            value={value.provider_id}
            onChange={(provider_id) => onChange({ provider_id })}
            options={ready.map((p) => ({
              value: p.id,
              label: labels.get(p.id)!,
              hint: p.account ?? undefined,
            }))}
          />
        </Field>
      ) : (
        <ModelPick
          value={value}
          list={ready}
          usual={t("Same as the review agent")}
          onChange={(next) => onChange(namedModel(next, ready, usual))}
        />
      )}
      {value.provider_id ? (
        <>
          {selection ? (
            <>
              <p className="text-fg2">
                {t("Memory reviews use {account} · {model}", {
                  account: automatic
                    ? [selection.provider, value.provider_id].join(" · ")
                    : selection.provider,
                  model: selection.model,
                })}
              </p>
              {automatic && <ReviewCost selection={selection} />}
            </>
          ) : (
            !checking && (
              <p role="alert">
                {automatic
                  ? t("No lower-cost model with a verified price is available on this account.")
                  : t(
                      "This account or model cannot do memory reviews here. Choose a connected OpenAI API account that this workspace may use, and a supported model.",
                    )}
              </p>
            )
          )}
          {(!automatic || selection) && (
            <p className="text-fg2">
              {t(
                "Your messages, this agent’s finished replies and the names of tools and skills it used in one-to-one chats are sent to this account to find memories and skills. If the account, its access here or the model changes, memory reviews pause. No other AI takes over.",
              )}
            </p>
          )}
        </>
      ) : null}
      <p className="text-fg2">
        {automatic
          ? t(
              "For scheduled reviews and reviews you request before clearing, Chausar chooses the lowest maximum cost on this account. If prices are missing or the review would no longer cost less, it skips the review.",
            )
          : t("Applies to automatic reviews only. A review you start in a chat uses the AI that chat used.")}
      </p>
    </fieldset>
  );
}
