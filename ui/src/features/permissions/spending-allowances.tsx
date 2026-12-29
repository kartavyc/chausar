import type { Allowance, ConnectionBrief } from "@/contracts";
import { useHasAll, useOp } from "@/engine";
import { t } from "@/i18n";
import { ErrorNote, Load } from "@/kit";
import { useCan } from "@/shell/role";
import { Link } from "@/shell/router";
import { formatSpendingAmount } from "./spending-limit-money";

export function ServiceAllowances({ workspace, currency }: { workspace: string; currency?: string }) {
  const query = useOp("connectors.list", {}, { topics: ["connections"] });
  const route = ["connections.start", "connections.finish", "connections.allowance_set"] as const;
  const can = useCan();
  const manage = useHasAll(route) && route.every(can);
  const heading = (
    <h3 className="font-semibold text-fg">{t("Paid service allowances · {workspace}", { workspace })}</h3>
  );
  if (query.error)
    return (
      <div>
        {heading}
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      </div>
    );
  return (
    <Load query={query} rows={1}>
      {({ connectors }) => {
        const accounts = connectors
          .filter((c) => c.priced)
          .flatMap((c) =>
            c.connections
              .filter((a) => a.state === "ready" || a.state === "expired" || a.state === "needs_attention")
              .map((account) => ({ account, name: c.name })),
          );
        if (!accounts.length) return null;
        return (
          <div className="space-y-2 border-t border-line pt-3 text-sm text-fg2">
            <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
              {heading}
              {manage && (
                <Link to="/connections" className="underline underline-offset-2">
                  {t("Review connections")}
                </Link>
              )}
            </div>
            <p>
              {t(
                "An allowance can let agents use a service without asking. Without a matching permission, paid requests need approval. The account limit still applies.",
              )}
            </p>
            <ul className="divide-y divide-line">
              {accounts.map(({ account, name }) => (
                <li
                  key={account.id}
                  className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1 py-2"
                >
                  <div>
                    <div className="font-medium text-fg">
                      {name}
                      {account.label && account.label !== name && <> · {account.label}</>}
                    </div>
                    {account.account && account.account !== account.label && <div>{account.account}</div>}
                    {(account.state !== "ready" || account.orphaned) && (
                      <div>{t("Check this connection before use.")}</div>
                    )}
                  </div>
                  <ServiceBalance account={account} currency={currency} />
                </li>
              ))}
            </ul>
          </div>
        );
      }}
    </Load>
  );
}

function ServiceBalance({ account, currency }: { account: ConnectionBrief; currency?: string }) {
  const query = useOp(
    "connections.allowance",
    { id: account.id },
    { topics: ["policies", "policy_uses", "receipts", "connections"], every: 60_000 },
  );
  if (query.error) return <ErrorNote error={query.error} onRetry={() => void query.refetch()} />;
  return (
    <Load query={query} rows={1}>
      {(data) =>
        data.connection_id !== account.id || !data.priced ? (
          <ErrorNote
            error={{ message: t("Could not verify this service allowance.") }}
            onRetry={() => void query.refetch()}
          />
        ) : (
          <Balance data={data} currency={currency} />
        )
      }
    </Load>
  );
}

function Balance({ data, currency }: { data: Allowance; currency?: string }) {
  const { monthly, left, used } = data;
  if (!monthly) return <span>{t("No 30-day allowance set")}</span>;
  return (
    <div className="nums">
      <div className="font-medium text-fg">
        {left?.currency === monthly.currency
          ? t("{left} left of {amount}", {
              left: formatSpendingAmount(left),
              amount: formatSpendingAmount(monthly),
            })
          : t("Remaining allowance unavailable")}
      </div>
      {used?.currency === monthly.currency && (
        <div>{t("{amount} used in the last 30 days", { amount: formatSpendingAmount(used) })}</div>
      )}
      {currency && currency !== monthly.currency && (
        <div>{t("The account limit blocks payments outside {currency}.", { currency })}</div>
      )}
    </div>
  );
}
