import { t } from "@/i18n";
import { Button } from "@/kit";
import { useCan } from "@/shell/role";
import { go } from "@/shell/router";
import type { useDirectOrder } from "./direct-order";
import { GenerationDetails } from "./generation-details";

type Order = ReturnType<typeof useDirectOrder>;

export function FindOrders({ close }: { close: () => void }) {
  const can = useCan();
  if (!can("content.generations")) return null;
  return (
    <Button
      size="sm"
      kind="ghost"
      onClick={() => {
        close();
        go("/content?view=generations");
      }}
    >
      {t("Check previous orders")}
    </Button>
  );
}

export function OrderRecovery({ order }: { order: Order }) {
  const review = order.current;
  if (!review?.quote.paid) return null;
  if (!order.supported)
    return <p>{t("Update the connected server to check previous orders before paying.")}</p>;
  if (review.lost)
    return (
      <div className="space-y-2">
        <p>
          {review.missing
            ? t(
                "No order has appeared yet. Check again or review the price before deciding whether to send it.",
              )
            : t(
                "We could not confirm this order. Check it before paying again. Checking won’t send another request.",
              )}
        </p>
        <Button size="sm" busy={order.busy} onClick={order.check}>
          {t("Check this order")}
        </Button>
      </div>
    );
  if (review.another) return <p>{t("This is a separate order. The provider can charge you again.")}</p>;
  const previous = review.previous;
  if (!previous) return null;
  const resolved =
    ["done", "failed", "cancelled"].includes(previous.state) ||
    (previous.state === "uncertain" && !!previous.charge);
  return (
    <div>
      <p className="font-medium">{t("You already ordered this. No new request was sent.")}</p>
      <GenerationDetails key={previous.id} g={previous} />
      <div className="flex flex-wrap gap-2">
        <Button size="sm" busy={order.busy} onClick={order.check}>
          {t("Check this order")}
        </Button>
        {order.useExisting && previous.state === "done" && (
          <Button size="sm" disabled={order.busy} onClick={order.useExisting}>
            {t("Use this result")}
          </Button>
        )}
        {resolved && (
          <Button size="sm" disabled={order.busy} onClick={() => order.ask(previous.id)}>
            {t("Review a separate order")}
          </Button>
        )}
      </div>
    </div>
  );
}
