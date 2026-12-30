import type { GenerateOutcome, Quote, WorkflowStepView } from "@/contracts";
import { t } from "@/i18n";
import { money } from "@/kit";
import { isMoney } from "@/kit/view";
import { priceBasis } from "../approvals/review-words";

// Read the result that actually came back. A new quote could now have a different
// price or provider. Trial outputs and pins do not establish a real price.
export function recordedQuote(step: WorkflowStepView) {
  if (
    step.state !== "done" ||
    step.preview ||
    step.pinned ||
    step.shortened ||
    !["media", "tool", "browser", "computer"].includes(step.kind)
  )
    return;
  const call = step.input as { tool?: string } | undefined;
  const outcome = step.output as GenerateOutcome | undefined;
  const q =
    call?.tool === "content.generate_quote"
      ? (step.output as Quote)
      : call?.tool === "content.generate" && outcome?.needs_confirmation === true && !outcome.generation
        ? outcome.quote
        : undefined;
  if (!q || typeof q.paid !== "boolean" || typeof q.basis !== "string" || typeof q.model !== "string") return;
  if (q.amount != null && (!isMoney(q.amount) || q.amount.minor < 0)) return;
  return q;
}

export function QuoteResult({ step }: { step: WorkflowStepView }) {
  const q = recordedQuote(step);
  if (!q) return null;
  return (
    <section className="space-y-1 text-sm wrap-anywhere">
      <h3 className="font-medium">{t("Price checked. No order placed.")}</h3>
      <p className="nums">
        {!q.paid
          ? t("Free")
          : q.amount
            ? t("Estimated {amount}", { amount: money(q.amount, { exact: true }) + " " + q.amount.currency })
            : t("Price not known")}
      </p>
      <p className="text-fg2">
        {q.model} · {priceBasis(q.basis)}
      </p>
    </section>
  );
}
