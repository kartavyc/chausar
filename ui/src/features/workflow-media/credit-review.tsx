import { useQueries } from "@tanstack/react-query";
import { type ReactNode, useEffect, useState } from "react";
import { opQuery, useEngine, useHasAll, useWorkspace } from "@/engine";
import { t, tn } from "@/i18n";
import { said } from "@/i18n/said";
import { useOwner } from "@/shell/role";
import { creditKey, creditRequest, creditValue, ReviewNotes } from "./credits";
import { changedQuote, decision, type Order } from "./orders";
import type { Price } from "./review";

type Item = { service: string; request?: string; include: boolean };
type Notes = ReadonlyMap<string, unknown>;

// Credits belong to one provider. A quantity of four pictures is still one
// order. Repeat steps count separately, even when the lookup is shared.
export function creditItems(rows: Order[], read: (row: Order) => Price | undefined): Item[] {
  return rows.flatMap((row) => {
    if (row.step.paused || row.captions) return [];
    const price = read(row);
    const q = price?.error ? undefined : price?.data;
    if (q?.paid === false || (!q && row.request?.provider?.paid === false)) return [];
    const service = row.request?.provider?.title ?? "";
    const mode = decision(row.input);
    const request =
      mode !== "later" && q && row.request?.ask && q.provider === row.request.provider.id
        ? creditRequest({ input: row.input, service, model: q.model, basis: q.basis, amount: q.amount })
        : undefined;
    return [{ service, request, include: mode !== "quote" && !changedQuote(row.input, q) }];
  });
}

export function creditTotals(items: Item[], notes: Notes) {
  const amounts = new Map<string, bigint>();
  let unknown = 0;
  for (const { service, request, include } of items) {
    if (!include) continue;
    const value = request && notes.get(request);
    if (!creditValue(value)) {
      unknown++;
      continue;
    }
    const [whole, fraction = ""] = value.split(".");
    const units = BigInt(whole + fraction.padEnd(6, "0"));
    amounts.set(service, (amounts.get(service) ?? 0n) + units);
  }
  const totals = [...amounts].map(([service, units]) => {
    const text = units.toString().padStart(7, "0");
    return { service, credits: (text.slice(0, -6) + "." + text.slice(-6)).replace(/\.?0+$/, "") };
  });
  return { totals, unknown };
}

const empty: Notes = new Map();

export function CreditReview({
  rows,
  read,
  children,
}: {
  rows: Order[];
  read: (row: Order) => Price | undefined;
  children: ReactNode;
}) {
  const owner = useOwner();
  const available = useHasAll(["settings.get", "settings.set"]);
  const workspace = useWorkspace().id;
  const items = creditItems(rows, read);
  const requests = [...new Set(items.flatMap((item) => (item.request ? [item.request] : [])))];
  // Never carry estimates over while hashing a new workspace or edited request.
  const signature = JSON.stringify([workspace, requests]);
  const [lookup, setLookup] = useState<{ signature: string; keys: string[] }>();
  const enabled = !!owner && available && requests.length > 0;
  useEffect(() => {
    if (!enabled) return;
    let cancelled = false;
    const [id, orders] = JSON.parse(signature) as [string, string[]];
    void Promise.all(orders.map((order) => creditKey(id, order)))
      .then((keys) => {
        if (!cancelled) setLookup({ signature, keys });
      })
      .catch(() => {
        /* A secure context is needed to look up notes. */
      });
    return () => {
      cancelled = true;
    };
  }, [enabled, signature]);
  if (!enabled || lookup?.signature !== signature) return <ReviewNotes value={empty}>{children}</ReviewNotes>;
  return (
    <Saved items={items} requests={requests} keys={lookup.keys}>
      {children}
    </Saved>
  );
}

function Saved({
  items,
  requests,
  keys,
  children,
}: {
  items: Item[];
  requests: string[];
  keys: string[];
  children: ReactNode;
}) {
  const engine = useEngine();
  const workspace = useWorkspace();
  const queries = useQueries({
    queries: keys.map((key) => opQuery(engine, workspace.id, "settings.get", { key })),
  });
  const notes = new Map(
    requests.map((order, i) => [order, queries[i]?.isSuccess ? queries[i]?.data : undefined]),
  );
  return (
    <ReviewNotes value={notes}>
      <CreditSummary items={items} notes={notes} />
      {children}
    </ReviewNotes>
  );
}

export function CreditSummary({ items, notes }: { items: Item[]; notes: Notes }) {
  const { totals, unknown } = creditTotals(items, notes);
  if (!totals.length) return null;
  return (
    <div className="space-y-1 border-l-2 border-field pl-3" aria-live="polite">
      <p className="font-medium">{t("Your credit estimates for one use of each order")}</p>
      {totals.map(({ service, credits }) => (
        <p key={service} className="nums">
          {said(service)} · {credits === "1" ? t("1 credit") : t("{credits} credits", { credits })}
        </p>
      ))}
      {unknown > 0 && (
        <p>
          {tn(
            unknown,
            "1 step excluded without a fixed credit estimate.",
            "{n} steps excluded without fixed credit estimates.",
          )}
        </p>
      )}
      <p className="text-fg2">
        {t("These notes do not show a balance or a bill. The provider may charge your account.")}
      </p>
    </div>
  );
}
