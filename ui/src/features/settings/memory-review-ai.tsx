import type { Choice, EnableReviews, ReadReviews, ReviewSelection, ReviewStatus } from "@/contracts";
import { useOp } from "@/engine";
import { namedModel } from "@/features/agents/required-ai";
import { works } from "@/features/ai/ask";
import { ModelPick } from "@/features/ai/model-pick";
import { useProviders } from "@/features/ai/use-providers";
import { t } from "@/i18n";
import { ErrorNote } from "@/kit";

// Older engines have none of these, and refuse them. Only send them once the status has `memory_ai`.
export type MemoryAiStatus = {
  choice?: Choice | null;
  needs_consent: boolean;
  selection?: ReviewSelection | null;
};
export type WithMemoryAi = ReviewStatus & { memory_ai?: MemoryAiStatus };
export type AskMemoryAi = ReadReviews & { memory_ai?: Choice };
export type AllowMemoryAi = EnableReviews & { memory_ai?: { choice: Choice; seen: string } };

/** The owner's separate AI for automatic memory reviews. An empty choice keeps the agent's own. */
export function MemoryReviewAi({
  value,
  checking,
  selection,
  onChange,
}: {
  value: Choice;
  checking: boolean;
  selection?: ReviewSelection | null;
  onChange: (choice: Choice) => void;
}) {
  const { query, list } = useProviders();
  const usual = useOp("providers.choices", {}, { topics: ["providers"] }).data?.default;
  const ready = list.filter(works);
  return (
    <fieldset className="grid gap-2">
      <legend className="mb-2 font-medium">{t("AI for memory reviews")}</legend>
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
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
            <p className="text-fg2">
              {t("Memory reviews use {account} · {model}", {
                account: selection.provider,
                model: selection.model,
              })}
            </p>
          ) : (
            !checking && (
              <p role="alert">
                {t(
                  "This account or model cannot do memory reviews here. Choose a connected OpenAI API account that this workspace may use, and a supported model.",
                )}
              </p>
            )
          )}
          <p className="text-fg2">
            {t(
              "Your messages, this agent’s finished replies and the names of tools and skills it used in one-to-one chats are sent to this account to find memories and skills. If the account, its access here or the model changes, memory reviews pause. No other AI takes over.",
            )}
          </p>
        </>
      ) : null}
      <p className="text-fg2">
        {t("Applies to automatic reviews only. A review you start in a chat uses the AI that chat used.")}
      </p>
    </fieldset>
  );
}
