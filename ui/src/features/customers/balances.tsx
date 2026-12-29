import { useMemo, useState } from "react";
import type { Owed } from "@/contracts";
import { useHas, useOp } from "@/engine";
import { t, tn } from "@/i18n";
import { ErrorNote, date, money } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useMay } from "@/shell/role";

type Balance = { amounts: Map<string, number>; invoices: Owed[] };

// Use the report's live buyer IDs and open balances. A receipt, a linked lead
// or a message about an invoice is not evidence that the balance changed.
export function balances(invoices: Owed[]) {
  const byId = new Map<string, Balance>();
  for (const row of invoices) {
    if (!row.customer) continue;
    const balance: Balance = byId.get(row.customer) ?? { amounts: new Map(), invoices: [] };
    balance.invoices.push(row);
    balance.amounts.set(row.currency, (balance.amounts.get(row.currency) ?? 0) + row.minor);
    byId.set(row.customer, balance);
  }
  return byId;
}

export function useBalances(enabled = true) {
  const has = useHas("money.receivables");
  const may = useMay("money.receivables");
  const visible = enabled && has && may;
  const q = useOp(
    "money.receivables",
    {},
    {
      enabled: visible,
      topics: ["objects", "money", "privacy", "devices"],
      every: 60000,
    },
  );
  const rows = visible && !q.error ? q.data?.invoices : undefined;
  const amounts = useMemo(() => rows && balances(rows), [rows]);
  return { visible, amounts, error: visible && q.error, retry: () => void q.refetch() };
}

export function Totals({ balance }: { balance: Balance }) {
  return Array.from(balance.amounts, ([currency, minor]) => (
    <span key={currency} className="nums block font-semibold wrap-anywhere">
      {Number.isSafeInteger(minor) ? money({ currency, minor }) : t("Check invoices")}
    </span>
  ));
}

export function CustomerBalance({ id }: { id: string }) {
  const [expanded, setExpanded] = useState(false);
  const { visible, amounts, error, retry } = useBalances();
  if (!visible) return null;
  if (error) return <ErrorNote error={error} onRetry={retry} />;
  const balance = amounts?.get(id);
  return (
    <section aria-label={t("Still owed")}>
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h3 className="font-medium">{t("Still owed")}</h3>
        {balance ? (
          <div className="text-right text-xl">
            <Totals balance={balance} />
          </div>
        ) : (
          <span className="text-sm text-mute">{amounts ? t("No open invoice balance") : t("Checking")}</span>
        )}
      </div>
      {balance && (
        <details className="mt-1" onToggle={(e) => setExpanded(e.currentTarget.open)}>
          <summary className="cursor-pointer rounded-sm text-sm text-link">
            {tn(balance.invoices.length, "1 open invoice", "{n} open invoices")}
          </summary>
          {expanded && (
            <ul className="divide-y divide-line">
              {balance.invoices.map((row) => (
                <li key={row.invoice}>
                  <button
                    type="button"
                    className="flex w-full flex-wrap items-baseline justify-between gap-x-2 rounded-sm py-2 text-left hover:bg-hover wrap-anywhere"
                    onClick={() => openPanel("invoice", row.invoice)}
                  >
                    <span>{row.number || t("Invoice")}</span>
                    <span className="nums font-medium">
                      {Number.isSafeInteger(row.minor) ? money(row) : t("Check invoices")}
                    </span>
                    {row.due_date && (
                      <span className="w-full text-sm text-fg2">
                        {t("Due {date}", {
                          date: date(Date.parse(row.due_date + "T00:00:00Z"), {
                            year: true,
                            timeZone: "UTC",
                          }),
                        })}
                        {row.days_late > 0 && " · " + tn(row.days_late, "1 day overdue", "{n} days overdue")}
                      </span>
                    )}
                  </button>
                </li>
              ))}
            </ul>
          )}
        </details>
      )}
    </section>
  );
}
