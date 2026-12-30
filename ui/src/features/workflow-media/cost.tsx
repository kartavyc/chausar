/**
 * What a media step would cost, shown in its settings before anyone is asked to approve a run. The
 * figure and how it was worked out are the engine's own (`content.generate_quote`, a local read
 * that sends nothing). When the engine has no price, none is made up.
 */
import type {
  GenerationProvider,
  GenerationSpend,
  Quote,
  WorkflowDefinition,
  WorkflowNode,
  WorkflowSettings,
} from "@/contracts";
import { useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { ErrorNote, money } from "@/kit";
import { priceBasis } from "../approvals/review-words";
import { OrderLimits, OrderWarning } from "../content/order-limits";
import { kindNames } from "../workflows/words";
import { Part } from "../workflows/rows";
import { mediaRequest, type MediaRequest } from "./request";
import { CreditReview } from "./credit-review";
import { Credits } from "./credits";
import { type Order, changedQuote, decision, localCaptions, mediaTool, orderOf, orders } from "./orders";
import { Prices, type Price, Summary, approvalReason } from "./review";

export function MediaCost({
  tool,
  input,
  settings,
}: {
  tool: string;
  input: unknown;
  settings?: WorkflowSettings;
}) {
  const media = mediaTool(tool, input, settings?.values);
  if (!media) return null;
  if (media.name === "content.transcribe") return <CaptionCost input={media.input} />;
  return (
    <PriceList
      items={[{ step: { id: "step", kind: "media" }, input: media.input, captions: false }]}
      single
    />
  );
}

export function hasMedia(def: WorkflowDefinition) {
  return def.nodes?.some((n) => !!orderOf(n, def.settings?.values));
}

export function MediaPrices({
  steps,
  settings,
  pick,
}: {
  steps?: WorkflowNode[];
  settings?: WorkflowSettings;
  pick?: (id: string) => void;
}) {
  const media = orders(steps ?? [], settings?.values);
  if (!media.length) return null;
  return <PriceList items={media} pick={pick} />;
}

function PriceList({
  items,
  single,
  pick,
}: {
  items: Order[];
  single?: boolean;
  pick?: (id: string) => void;
}) {
  const can = useHas("content.generate_quote");
  const available = useHas("content.providers");
  const providers = useOp(
    "content.providers",
    {},
    {
      enabled: items.some(({ step, captions }) => !step.paused && !captions),
      topics: ["connections"],
    },
  );
  const supported = useHas("content.spend");
  const spending = useOp(
    "content.spend",
    {},
    {
      enabled: supported && items.some(({ step, captions }) => !step.paused && !captions),
      topics: ["content", "content_generations", "policies"],
    },
  );
  const report = supported && !spending.error ? spending.data : undefined;
  const rows = items.map((row) => {
    if (row.step.paused || row.captions || providers.error || !providers.data) return row;
    return { ...row, request: mediaRequest(row.input, providers.data) };
  });
  const show = (row: Order, price?: Price, title?: string) => {
    if (row.step.paused)
      return (
        <p>
          {title} · {t("Paused")}
        </p>
      );
    if (row.captions) return <CaptionCost input={row.input} title={title} />;
    const request = row.request;
    const changed = !price?.error && changedQuote(row.input, price?.data);
    return (
      <Part title={title ?? t("Cost")}>
        <div className="flex flex-col gap-1" aria-live="polite">
          {providers.error ? (
            <ErrorNote error={providers.error} onRetry={() => void providers.refetch()} />
          ) : !available || !can ? (
            <>
              <p>{t("Price not known")}</p>
              <p className="text-sm text-fg2">{t("Update the connected Chausar server to see prices.")}</p>
            </>
          ) : !request ? (
            <p className="text-mute">{t("Working out the price")}</p>
          ) : !request.ask ? (
            <>
              <p>{t("Price not known")}</p>
              <p className="text-sm text-fg2">{reason(request)}</p>
              {request.provider && <Notes provider={request.provider} picked={false} />}
            </>
          ) : price?.error ? (
            <ErrorNote error={price.error} onRetry={() => void price.refetch()} />
          ) : price?.data ? (
            <>
              <Priced report={report} summary={!single} request={request} q={price.data} />
              {price.data.paid && (
                <Credits
                  input={row.input}
                  service={request.provider.title}
                  model={price.data.model}
                  basis={price.data.basis}
                  amount={price.data.amount}
                  editable={single}
                />
              )}
            </>
          ) : (
            <p className="text-mute">{t("Working out the price")}</p>
          )}
          {report &&
            !changed &&
            !price?.error &&
            price?.data?.paid &&
            request?.ask &&
            decision(row.input) === "approval" &&
            (request.ask.kind === "image" || request.ask.kind === "video") && (
              <OrderWarning report={report} count={request.ask.count ?? 1} automated />
            )}
          {changed ? (
            <p className="text-sm text-fg2">
              {t(
                "The saved quote differs. This step will only check the new price. Review the quote before ordering.",
              )}
            </p>
          ) : (
            (price?.error || !price?.data || price.data.paid) && (
              <Decision
                input={row.input}
                reason={approvalReason(row, price?.error ? undefined : price?.data, report)}
                unavailable={!report}
              />
            )
          )}
        </div>
      </Part>
    );
  };
  return (
    <Prices rows={can && available ? rows : []}>
      {(read) =>
        single ? (
          show(rows[0]!, read(rows[0]!))
        ) : (
          <section aria-label={t("Media costs")} className="space-y-2 text-sm wrap-anywhere">
            <h3 className="font-medium">{t("Media costs")}</h3>
            <p className="text-fg2">
              {t("Prices are for one use of each step. A run can skip or repeat steps.")}
            </p>
            <Summary rows={rows} read={read} report={report} />
            <CreditReview rows={rows} read={read}>
              <ul className="divide-y divide-line">
                {rows.map((row) => {
                  const { step } = row;
                  const title = step.title?.trim() || t(kindNames[step.kind]);
                  return (
                    <li className="py-2" key={step.id}>
                      {show(row, read(row), title)}
                      {pick && (
                        <button
                          type="button"
                          className="mt-1 text-accent-text underline underline-offset-2"
                          onClick={() => pick(step.id)}
                        >
                          {t("Review {step}", { step: title })}
                        </button>
                      )}
                    </li>
                  );
                })}
              </ul>
            </CreditReview>
          </section>
        )
      }
    </Prices>
  );
}

function Decision({
  input,
  reason,
  unavailable,
}: {
  input: unknown;
  reason?: ReturnType<typeof approvalReason>;
  unavailable?: boolean;
}) {
  const mode = decision(input);
  return (
    <p className="text-sm text-fg2">
      {mode === "approval" && unavailable && !reason ? (
        t("Paid media approval settings are unavailable.")
      ) : mode === "approval" ? (
        <>
          {reason === "price"
            ? t("A saved permission cannot cover an unknown price.")
            : reason === "rule"
              ? t("This workspace requires owner approval even with a saved permission.")
              : t("With no prior spending permission")}{" "}
          · {t("You are asked to approve before it is sent.")}
        </>
      ) : mode === "quote" ? (
        t("Confirm cost is off, so this step only checks the price and makes nothing.")
      ) : (
        t(
          "The decision to place a paid order is set when this step runs. Check the cost setting before publishing.",
        )
      )}
    </p>
  );
}

type CostProps = { input: unknown; title?: string };

/** Captions have no price operation: the engine works it out from the file when the step runs. */
function CaptionCost({ input, title }: CostProps) {
  const free = localCaptions(input);
  return (
    <Part title={title ?? t("Cost")}>
      <p>{free ? t("Free. It is made on this computer.") : t("Price not known")}</p>
      {!free && (
        <p className="text-sm text-fg2">
          {t("Paid captions are charged by the length of the recording, which is not priced here.")}
        </p>
      )}
      {!free && <Decision input={input} />}
    </Part>
  );
}

function Priced({
  request: { ask, provider, picked },
  q,
  summary,
  report,
}: {
  report?: GenerationSpend;
  summary: boolean;
  request: Extract<MediaRequest, { ask: object }>;
  q: Quote;
}) {
  return (
    <>
      <Figure q={q} />
      {report && q.paid && (ask.kind === "image" || ask.kind === "video") && !summary && (
        <OrderLimits report={report} automated />
      )}
      <p className="text-sm text-mute wrap-anywhere">
        {said(provider.title)} · {q.model}
      </p>
      {q.paid && (
        <p className="text-sm text-fg2 wrap-anywhere">
          {q.amount ? priceBasis(q.basis) : said(provider.cost_note)}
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
    case "unsupported":
      return t("Choose a service that can make this type of media.");
    case "unknown_provider":
      return t("The chosen provider is not one Chausar knows.");
    case "filled_later":
      return t("An earlier step fills in {setting}, so there is no price yet.", { setting: t(r.setting) });
  }
}
