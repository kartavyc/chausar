import { useQueries } from "@tanstack/react-query";
import type { ReactNode } from "react";
import type { GenerateInput, Quote } from "@/contracts";
import { asError, type EngineError, opQuery, useEngine, useOp, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { money } from "@/kit";
import { estimate, type Order } from "./orders";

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

export function Summary({ rows, read }: { rows: Order[]; read: Parameters<Display>[0] }) {
  const { totals, unknown, approvals } = estimate(rows, (row) => {
    const price = read(row);
    return price?.error ? undefined : price?.data;
  });
  if (!approvals) return null;
  const amount = totals.map((m) => money(m, { exact: true })).join(" · ");
  return (
    <div className="space-y-1 border-l-2 border-field pl-3">
      <p className="font-medium">
        {tn(approvals, "1 step may need cost approval", "{n} steps may need cost approval")}
      </p>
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
        {t("Reviewing prices does not approve a charge. Provider credits are not reported here.")}
      </p>
    </div>
  );
}
