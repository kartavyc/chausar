import type { GenerateInput, GenerateOutcome, Quote, WorkflowRunView, WorkflowStepView } from "@/contracts";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { money } from "@/kit";
import { isMoney } from "@/kit/view";
import { priceBasis } from "../approvals/review-words";
import { Credits } from "./credits";
import { kindLabel, makesMedia } from "./fields";
import { mediaKind } from "./request";

// Only the resolved operation identifies a media step. A record from a
// different tool can have the very same keys, including "paid".
export function mediaCall(step: WorkflowStepView) {
  if (!["media", "tool", "browser", "computer"].includes(step.kind)) return;
  const call = step.input as { tool?: string; input?: unknown } | undefined;
  if (call?.tool === "content.generation_get") {
    const request = call.input as { id?: unknown } | undefined;
    return { tool: call.tool, lookupId: request?.id };
  }
  if (call?.tool && makesMedia(call.tool))
    return { tool: call.tool, input: call.input as GenerateInput | undefined };
}

// Carried results have no call input. The definition can identify which
// details to collapse, but can never establish that an order was placed.
export function isMediaStep(run: WorkflowRunView, step: WorkflowStepView) {
  if (step.input != null) return !!mediaCall(step);
  if (!step.pinned) return false;
  const config = run.definition.nodes?.find((n) => n.id === step.node_id)?.config;
  return !!mediaCall({ ...step, input: config });
}

export function completedCall(step: WorkflowStepView) {
  if (step.state === "done" && !step.preview && !step.pinned && !step.shortened) return mediaCall(step);
}

// A new quote could now have a different price or provider.
export function recordedQuote(step: WorkflowStepView) {
  const call = completedCall(step);
  const outcome = step.output as GenerateOutcome | undefined;
  const q =
    call?.tool === "content.generate_quote"
      ? (step.output as Quote)
      : call?.tool === "content.generate" && outcome?.needs_confirmation === true && !outcome.generation
        ? outcome.quote
        : undefined;
  if (
    !q ||
    typeof q.paid !== "boolean" ||
    typeof q.basis !== "string" ||
    typeof q.model !== "string" ||
    typeof q.provider !== "string" ||
    !q.provider.trim()
  )
    return;
  if (q.amount != null && (!q.paid || !isMoney(q.amount) || q.amount.minor < 0)) return;
  return q;
}

// Look up the service title used for the owner's note, never today's
// default provider, price or model.
export function ResultCredits({ input, quote }: { input: GenerateInput; quote: Quote }) {
  const providers = useOp("content.providers", {}, { topics: ["connections"] });
  const matches =
    (!input.provider || input.provider === quote.provider) && (!input.model || input.model === quote.model);
  const service = matches && !providers.error && providers.data?.find((p) => p.id === quote.provider)?.title;
  return (
    <Credits
      input={input}
      service={service || ""}
      model={quote.model}
      basis={quote.basis}
      amount={quote.amount}
    />
  );
}

export function MediaPrompt({ input }: { input?: GenerateInput }) {
  const kind = mediaKind(input?.kind);
  if (typeof input?.prompt !== "string") return null;
  return (
    <p className="whitespace-pre-wrap wrap-anywhere">
      {kind && <span className="text-fg2">{kindLabel(kind)} · </span>}
      {input.prompt}
    </p>
  );
}

export function QuoteResult({ step, credits }: { step: WorkflowStepView; credits?: boolean }) {
  const q = recordedQuote(step);
  if (!q) return null;
  const input = mediaCall(step)?.input;
  return (
    <section className="space-y-2 text-sm wrap-anywhere">
      <h3 className="font-medium">{t("Price checked. No order placed.")}</h3>
      <MediaPrompt input={input} />
      <div className="space-y-1 rounded-md border border-line bg-inner px-3 py-2">
        <p className="nums text-base font-semibold">
          {!q.paid
            ? t("Free")
            : q.amount
              ? t("Estimated {amount}", {
                  amount: money(q.amount, { exact: true }) + " " + q.amount.currency,
                })
              : t("Price not known")}
        </p>
        {credits && input && q.paid && <ResultCredits input={input} quote={q} />}
        <p className="text-fg2">
          {q.provider} · {q.model}
        </p>
        {q.paid && q.amount && <p className="text-fg2">{priceBasis(q.basis)}</p>}
        {q.paid && !q.amount && (
          <p className="text-fg2">{t("The provider sets the final price if you order.")}</p>
        )}
      </div>
    </section>
  );
}
