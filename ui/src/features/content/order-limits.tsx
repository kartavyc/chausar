import type { GenerationSpend, Money } from "@/contracts";
import { t } from "@/i18n";

// Engines before the workspace limit know only the automated run setting.
type Orders = GenerationSpend & {
  open_units: number;
  open_limit?: number | null;
  pending_estimates: Money[];
  pending_unpriced: number;
};
export function openOrders(report?: GenerationSpend) {
  if (report && "open_units" in report && typeof report.open_units === "number") return report as Orders;
}

export function OrderLimits({ report, automated }: { report: GenerationSpend; automated?: boolean }) {
  const orders = openOrders(report);
  return (
    <div className="text-sm text-fg2">
      {automated && <p>{t("Paid pictures and videos per run · {count}", { count: report.limit })}</p>}
      {orders && (
        <p>
          {orders.open_limit == null
            ? t("Open paid pictures and videos in this workspace · {count}, no limit set", {
                count: orders.open_units,
              })
            : t("Open paid pictures and videos in this workspace · {count} of {limit}", {
                count: orders.open_units,
                limit: orders.open_limit,
              })}
        </p>
      )}
    </div>
  );
}
