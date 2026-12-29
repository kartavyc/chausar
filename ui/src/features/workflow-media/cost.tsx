/**
 * What a media step would cost, shown in its settings before anyone is asked to approve a run. The
 * figure and how it was worked out are the engine's own (`content.generate_quote`, a local read
 * that sends nothing). When the engine has no price, none is made up.
 */
import type { GenerationProvider, Quote, WorkflowNode } from "@/contracts";
import { useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { ErrorNote, money } from "@/kit";
import { OrderLimits } from "../content/order-limits";
import { kindNames } from "../workflows/words";
import { Part } from "../workflows/rows";
import { type MediaRequest, later, mediaRequest } from "./request";

export function MediaCost({ tool, input }: { tool: string; input: unknown }) {
  if (tool === "content.generate") return <GenerationCost input={input} />;
  if (tool === "content.transcribe") return <CaptionCost input={input} />;
  return null;
}

export function pricedStep(n: WorkflowNode) {
  return (
    (n.kind === "media" || n.kind === "tool") &&
    (n.config?.tool === "content.generate" || n.config?.tool === "content.transcribe")
  );
}

/** One quote per step. A branch may not run, or a loop may order the same thing many times. */
export function MediaPrices({ steps }: { steps?: WorkflowNode[] }) {
  const media = steps?.filter(pricedStep);
  if (!media?.length) return null;
  return (
    <section aria-label={t("Media costs")} className="space-y-1 text-sm wrap-anywhere">
      <h3 className="font-medium">{t("Media costs")}</h3>
      <p className="text-fg2">{t("Prices are for one use of each step. A run can skip or repeat steps.")}</p>
      <ul className="divide-y divide-line">
        {media.map((step) => {
          const title = step.title?.trim() || t(kindNames[step.kind]);
          return (
            <li className="py-2" key={step.id}>
              {step.paused ? (
                <p>
                  {title} · {t("Paused")}
                </p>
              ) : step.config?.tool === "content.generate" ? (
                <GenerationCost title={title} input={step.config.input} />
              ) : (
                <CaptionCost title={title} input={step.config?.input} />
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

type CostProps = { input: unknown; title?: string };

/** Captions have no price operation: the engine works it out from the file when the step runs. */
function CaptionCost({ input, title }: CostProps) {
  const engine = (input as { engine?: unknown } | undefined)?.engine;
  const free = !later(input) && (engine === undefined || engine === "local");
  return (
    <Part title={title ?? t("Cost")}>
      <p>{free ? t("Free. It is made on this computer.") : t("Price not known")}</p>
      {!free && (
        <p className="text-sm text-fg2">
          {t("Paid captions are charged by the length of the recording, which is not priced here.")}
        </p>
      )}
    </Part>
  );
}

function GenerationCost({ input, title }: CostProps) {
  const can = useHas("content.generate_quote");
  const providers = useOp("content.providers", {}, { topics: ["connections"] });
  const request = providers.data ? mediaRequest(input, providers.data) : undefined;
  return (
    <Part title={title ?? t("Cost")}>
      <div className="flex flex-col gap-1" aria-live="polite">
        {providers.error ? (
          <ErrorNote error={providers.error} onRetry={() => void providers.refetch()} />
        ) : !request ? (
          <p className="text-mute">{t("Working out the price")}</p>
        ) : !request.ask ? (
          <>
            <p>{t("Price not known")}</p>
            <p className="text-sm text-fg2">{reason(request)}</p>
          </>
        ) : !can ? (
          <>
            <p>{t("Price not known")}</p>
            <p className="text-sm text-fg2">{t("Update the connected Chausar server to see prices.")}</p>
          </>
        ) : (
          <Priced
            summary={!!title}
            request={request}
            confirm={(input as { confirm_cost?: unknown }).confirm_cost}
          />
        )}
      </div>
    </Part>
  );
}

function Priced({
  request: { ask, provider, picked },
  confirm,
  summary,
}: {
  summary: boolean;
  request: Extract<MediaRequest, { ask: object }>;
  confirm: unknown;
}) {
  const quote = useOp("content.generate_quote", ask, { topics: [] });
  if (quote.error) return <ErrorNote error={quote.error} onRetry={() => void quote.refetch()} />;
  const q = quote.data;
  if (!q) return <p className="text-mute">{t("Working out the price")}</p>;
  return (
    <>
      <Figure q={q} />
      {!summary && q.paid && (ask.kind === "image" || ask.kind === "video") && <RunLimits />}
      <p className="text-sm text-mute wrap-anywhere">
        {said(provider.title)} · {q.model}
      </p>
      {q.paid && (!summary || !q.amount) && (
        <p className="text-sm text-fg2 wrap-anywhere">
          {q.amount ? said(q.basis) : said(provider.cost_note)}
        </p>
      )}
      {!summary && q.paid && (
        <p className="text-sm text-fg2">
          {q.amount && q.estimate
            ? t("This is an estimate. The provider's bill decides what you pay.")
            : !q.amount
              ? t("The provider charges your account. There is no figure to show beforehand.")
              : null}
        </p>
      )}
      <Notes provider={provider} picked={picked} />
      {q.paid && !later(confirm) && (
        <p className="text-sm text-fg2">
          {confirm === true
            ? t("You are asked to approve before it is sent.")
            : t("Confirm cost is off, so this step only checks the price and makes nothing.")}
        </p>
      )}
    </>
  );
}

function Figure({ q }: { q: Quote }) {
  if (!q.paid) return <p>{t("Free. It is made on this computer.")}</p>;
  if (!q.amount) return <p>{t("Price not known")}</p>;
  const amount = money(q.amount, { exact: true });
  return (
    <p className="nums font-medium">
      {q.estimate ? t("About {amount}, from the published price list", { amount }) : amount}
    </p>
  );
}

function Notes({ provider, picked }: { provider: GenerationProvider; picked: boolean }) {
  const name = said(provider.title);
  return (
    <>
      {picked && provider.paid && (
        <p className="text-sm text-fg2">
          {t("No provider is chosen, so the first connected one is used. Right now that is {provider}.", {
            provider: name,
          })}
        </p>
      )}
      {provider.connector && !provider.connected && (
        <p className="text-sm text-fg2">
          {t("{provider} is not connected, so this step cannot run yet.", { provider: name })}
        </p>
      )}
    </>
  );
}

function reason(r: Extract<MediaRequest, { ask?: undefined }>): string {
  switch (r.why) {
    case "settings":
      return t("An earlier step fills in these settings, so there is no price yet.");
    case "no_kind":
      return t("Choose what to make to see the price.");
    case "kind":
      return t("What to make is not fixed here, so there is no price yet.");
    case "no_words":
      return t("Speech is priced by its length, and the words are not all written here.");
    case "no_provider":
      return t("Nothing that can make this is connected yet.");
    case "unknown_provider":
      return t("The chosen provider is not one Chausar knows.");
    case "filled_later":
      return t("An earlier step fills in {setting}, so there is no price yet.", { setting: t(r.setting) });
  }
}

function RunLimits() {
  const supported = useHas("content.spend");
  const report = useOp(
    "content.spend",
    {},
    { enabled: supported, topics: ["content", "content_generations", "policies"] },
  );
  if (!supported || !report.data) return null;
  return <OrderLimits report={report.data} automated />;
}
