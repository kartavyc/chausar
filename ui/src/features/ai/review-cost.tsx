import type { ReviewSelection } from "@/contracts";
import { locale, t } from "@/i18n";

export type PricedReview = ReviewSelection & {
  comparison?: {
    provider_id: string;
    input_bytes: number;
    agent_micros: number;
    review_micros: number;
  } | null;
};

export function ReviewCost({ selection }: { selection: PricedReview }) {
  const price = selection.comparison;
  if (!price) return null;
  const dollars = new Intl.NumberFormat(locale(), {
    style: "currency",
    currency: "USD",
    maximumFractionDigits: 6,
  });
  return (
    <p className="text-fg2">
      {t(
        "For {bytes} bytes of text, the maximum cost is {review} with this model and {agent} with the agent’s model. The actual cost depends on the review.",
        {
          bytes: new Intl.NumberFormat(locale()).format(price.input_bytes),
          review: dollars.format(price.review_micros / 1_000_000),
          agent: dollars.format(price.agent_micros / 1_000_000),
        },
      )}
    </p>
  );
}
