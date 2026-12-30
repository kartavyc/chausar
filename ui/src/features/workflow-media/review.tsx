import { useQueries } from "@tanstack/react-query";
import type { ReactNode } from "react";
import type { GenerateInput, GenerationSpend, Quote } from "@/contracts";
import { asError, type EngineError, opQuery, useEngine, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { money } from "@/kit";
import { needsReview } from "../content/media-approval";
import { mediaKind } from "./request";
import { changedQuote, decision, estimate, type Order } from "./orders";

export type Price = { data?: Quote; error: EngineError | null; refetch: () => unknown };
type Display = (read: (row: Order) => Price | undefined) => ReactNode;

/** The figures and the subtotal always come from the same query results. */
export function Prices({ rows, children }: { rows: Order[]; children: Display }) {
  const unique = new Map<string, GenerateInput>();
  for (const { request } of rows) if (request?.ask) unique.set(JSON.stringify(request.ask), request.ask);
  const asks = [...unique.values()];
  if (!asks.length) return children(() => undefined);
  if (asks.length === 1) return <Single ask={asks[0]!}>{children}</Single>;
  return <Several asks={asks}>{children}</Several>;
}

function Single({ ask, children }: { ask: GenerateInput; children: Display }) {
  const price = useOp("content.generate_quote", ask);
  return children((row) => (row.request?.ask ? price : undefined));
}

function Several({ asks, children }: { asks: GenerateInput[]; children: Display }) {
  const engine = useEngine();
  const ws = useWorkspace();
  const quotes = useQueries({
    queries: asks.map((ask) => opQuery(engine, ws.id, "content.generate_quote", ask)),
  });
  const byInput = new Map(asks.map((ask, i) => [JSON.stringify(ask), quotes[i]]));
  return children((row) => {
    const quote = byInput.get(JSON.stringify(row.request?.ask));
    return quote && { data: quote.data, error: quote.error && asError(quote.error), refetch: quote.refetch };
  });
}

// Missing step inputs do not establish a provider's price. Only an actual
// unpriced quote, or a rule on a known paid type, establishes mandatory review.
export function approvalReason(row: Order, quote?: Quote, report?: GenerationSpend) {
  if (row.captions || row.step.paused || decision(row.input) !== "approval" || quote?.paid === false) return;
  if (quote?.paid && !quote.amount) return "price";
  const kind = mediaKind((row.input as GenerateInput | undefined)?.kind);
  if (kind && (quote?.paid || row.request?.provider?.paid) && needsReview(report, kind)) return "rule";
}

// A per-step check misses, for example, a batch of four pictures followed
// by a video when the run limit is four. Do not count a price-only request.
export function pictureUnits(rows: Order[], read: (row: Order) => Quote | undefined) {
  let units = 0;
  for (const row of rows) {
    const ask = row.request?.ask;
    if (row.step.paused || row.captions || !ask || (ask.kind !== "image" && ask.kind !== "video")) continue;
    const quote = read(row);
    if (!quote?.paid || decision(row.input) !== "approval" || changedQuote(row.input, quote)) continue;
    const count = ask.count ?? 1;
    if (Number.isSafeInteger(count) && count > 0) units += count;
  }
  return units;
}

export function Summary({
  rows,
  read,
  report,
}: {
  rows: Order[];
  read: Parameters<Display>[0];
  report?: GenerationSpend;
}) {
  const priceOf = (row: Order) => {
    const price = read(row);
    return price?.error ? undefined : price?.data;
  };
  const { totals, unknown, approvals } = estimate(rows, priceOf);
  const required = rows.filter((row) => approvalReason(row, priceOf(row), report)).length;
  if (!approvals) return null;
  const units = pictureUnits(rows, priceOf);
  const amount = totals.map((m) => money(m, { exact: true })).join(" · ");
  return (
    <div className="space-y-1 border-l-2 border-field pl-3">
      {required > 0 && (
        <p className="font-medium">
          {tn(required, "1 step needs owner approval", "{n} steps need owner approval")}
        </p>
      )}
      {approvals > required && (
        <p className="font-medium">
          {tn(approvals - required, "1 step may need cost approval", "{n} steps may need cost approval")}
        </p>
      )}
      {report && units > report.limit && approvals > 1 && (
        <p>
          {t(
            "One new order per step would need {count} paid pictures and videos. This run allows {limit}, even with approval.",
            { count: units, limit: report.limit },
          )}
        </p>
      )}
      {amount && approvals > 1 && (
        <p className="nums">
          {unknown
            ? t("Known estimates only · {amount}", { amount })
            : t("Estimated total for one use each · {amount}", { amount })}
        </p>
      )}
      {!!unknown && (
        <p>{tn(unknown, "1 step has no fixed cost yet.", "{n} steps have no fixed cost yet.")}</p>
      )}
      <p className="text-fg2">
        {t("Reviewing prices does not approve a charge. Credit estimates are separate from currency totals.")}
      </p>
    </div>
  );
}
