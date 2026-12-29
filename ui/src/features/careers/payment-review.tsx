import { useState } from "react";
import type { PaymentFinding, PaymentReview } from "@/contracts";
import { useAction, useHas, useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, ErrorNote, Section, Status, clock, date, money } from "@/kit";
import { openPanel } from "@/shell/panel";
import { useCan, useOwner } from "@/shell/role";
import { Link } from "@/shell/router";

const stamp = (ms: number) => `${date(ms, { year: true })} · ${clock(ms)}`;

function finding(status: PaymentFinding) {
  switch (status) {
    case "confirmed":
      return t("Confirmed by provider");
    case "pending":
      return t("Payment pending");
    case "reversed":
      return t("Payment reversed");
    case "partial_refund":
      return t("Partly refunded");
    case "disputed":
      return t("Payment disputed");
    default:
      return t("Current status unknown");
  }
}

function next(status: PaymentFinding) {
  switch (status) {
    case "confirmed":
      return null;
    case "pending":
      return t("Wait for the provider to finish processing this payment, then check again.");
    case "reversed":
    case "partial_refund":
      return t("Compare the refund with the entry in Money. Checking leaves the books unchanged.");
    case "disputed":
      return t("Review the dispute with the provider before counting this payment.");
    case "disconnected":
      return t("Reconnect the account that made this link, then check again.");
    case "unavailable":
      return t("The provider did not answer. Check again when connected.");
    case "mismatch":
      return t("Compare the account, payment reference and amount with the original receipt.");
    default:
      return t("Check again or look up this payment with the provider.");
  }
}

export function usePaymentReviews(candidate?: string, payment?: string) {
  const owner = useOwner();
  const has = useHas("careers.payment_reviews");
  const enabled = owner === true && has;
  const query = useOp(
    "careers.payment_reviews",
    { candidate_id: candidate, payment_id: payment },
    {
      enabled,
      topics: [
        "careers_candidates",
        "careers_flags",
        "objects",
        "money",
        "privacy",
        "connections",
        "receipts",
      ],
    },
  );
  return {
    rows: enabled && !query.error ? query.data : undefined,
    error: enabled ? query.error : null,
    reload: () => enabled && void query.refetch(),
  };
}

function recovery(r: PaymentReview) {
  switch ("concern" in r && r.concern) {
    case "interrupted":
      return t("The last check was interrupted. Check again before counting this payment.");
    case "restored":
      return t("This copy may be missing a refund or dispute. Check with the provider again.");
    case "account_changed":
      return t(
        "Access to the original payment account changed. Check the connection and refresh the status.",
      );
    case "duplicate":
      return t("The provider already reported this payment for another link. Compare both entries in Money.");
    case "earlier_check":
      return t("The earlier check lacks account details. Check with the provider again.");
    default:
      return next(r.status);
  }
}

function History({ review: r }: { review: PaymentReview }) {
  return (
    <div className="space-y-1 text-sm text-fg2">
      <div className="flex flex-wrap gap-x-2">
        <Status tone={r.status === "confirmed" ? "done" : "needs"} className="whitespace-normal">
          {finding(r.status)}
        </Status>
        {r.checked_at != null &&
          ("concern" in r && r.concern === "interrupted"
            ? t("Check started {time}", { time: stamp(r.checked_at) })
            : t("Checked {time}", { time: stamp(r.checked_at) }))}
      </div>
      {r.first_confirmed_at != null && (
        <p className="nums">
          {t("First confirmed {time}", { time: stamp(r.first_confirmed_at) })}
          {r.last_confirmed_at != null &&
            r.last_confirmed_at !== r.first_confirmed_at &&
            ` · ${t("Last confirmed {time}", { time: stamp(r.last_confirmed_at) })}`}
          {r.provider_payment_id && ` · ${r.provider_payment_id}`}
        </p>
      )}
      {r.reversed_at != null && r.last_result !== "reversed" && (
        <p>{t("Reversal reported {time}", { time: stamp(r.reversed_at) })}</p>
      )}
      {r.last_result &&
        r.last_result !== "confirmed" &&
        r.last_result !== r.status &&
        r.last_result_at != null && (
          <p>
            {t("Last provider update · {result} · {time}", {
              result: finding(r.last_result),
              time: stamp(r.last_result_at),
            })}
          </p>
        )}
      {r.status !== "confirmed" && <p>{recovery(r)}</p>}
    </div>
  );
}

/** A candidate can have multiple outstanding payments. Never guess from the name or amount. */
export function usePaymentFollowUp(candidate: string, flag: string) {
  const { rows, error, reload } = usePaymentReviews(candidate);
  if (error) return { error: <ErrorNote error={error} onRetry={reload} /> };
  const review = rows?.find((r) => r.candidate_id === candidate && "flag_id" in r && r.flag_id === flag);
  if (!review || review.status === "confirmed") return {};
  return {
    payment: (
      <div className="pb-2 pl-10 narrow:pl-0">
        <Payment
          key={review.payment_id}
          candidate={candidate}
          id={review.payment_id}
          title={review.reference}
          review={review}
          reload={reload}
          showPerson
        />
        <p className="text-sm text-fg2">{t("Checking never charges the customer.")}</p>
      </div>
    ),
  };
}

/** A payment belongs on a customer record only via the payment's own customer field. */
export function CustomerPaymentHistory({ payment }: { payment: string }) {
  const { rows, error, reload } = usePaymentReviews(undefined, payment);
  if (error) return <ErrorNote error={error} onRetry={reload} />;
  const review = rows?.length === 1 ? rows[0] : undefined;
  return review && review.payment_id === payment ? (
    <div className="pb-2 wrap-anywhere">
      <History review={review} />
    </div>
  ) : null;
}

export function Payment({
  candidate,
  id,
  title,
  review,
  reload,
  showPerson,
  inDocument,
}: {
  candidate: string;
  id: string;
  title: string;
  review?: PaymentReview;
  reload: () => void;
  showPerson?: boolean;
  inDocument?: boolean;
}) {
  const can = useCan();
  const check = useAction("careers.payment_check", { quiet: true, onSuccess: reload });
  return (
    <div role="group" aria-label={title} className="w-full min-w-0 space-y-1 py-2 wrap-anywhere">
      <div className="flex flex-wrap items-center gap-2">
        {showPerson && review && (
          <Link to={`/careers/people/${candidate}`} className="font-medium underline">
            {review.name}
          </Link>
        )}
        {!inDocument && (
          <Button
            size="sm"
            className="h-auto max-w-full whitespace-normal py-1 wrap-anywhere"
            onClick={() => openPanel("doc", id)}
          >
            {title}
          </Button>
        )}
        {review && <span className="nums text-sm">{money(review.amount)}</span>}
        {can("careers.payment_check") && (
          <Button
            size="sm"
            kind="ghost"
            busy={check.isPending}
            onClick={() => check.mutate({ candidate_id: candidate, payment_id: id })}
          >
            {review?.first_confirmed_at != null ? t("Refresh payment status") : t("Check with provider")}
          </Button>
        )}
      </div>
      <div aria-live="polite" aria-atomic="true">
        {check.isPending ? (
          <p className="text-sm text-fg2">{t("Checking with the provider")}</p>
        ) : review ? (
          <History review={review} />
        ) : (
          <p className="text-sm text-fg2">{t("Unverified by provider")}</p>
        )}
      </div>
      {check.error && <ErrorNote error={check.error} />}
      {!review && check.data && !check.data.confirmed && (
        <p role="status" className="text-sm text-fg2">
          {said(check.data.text)} {next(check.data.status)}
        </p>
      )}
    </div>
  );
}

// Private context beside the saved report. Never copied into the candidate's text.
export function PaymentReviews({ candidate, payment }: { candidate?: string; payment?: string }) {
  const { rows, error, reload } = usePaymentReviews(candidate, payment);
  const [limit, setLimit] = useState(5);
  if (error) return <ErrorNote error={error} onRetry={reload} />;
  if (!rows?.length) return null;
  return (
    <Section title={candidate ? t("Payment checks for the owner") : t("Payment checks")}>
      <p className="mb-1 text-sm text-fg2">
        {candidate && t("These updates are separate from the saved report.")}{" "}
        {t("Checking never charges the customer.")}
      </p>
      <div className="divide-y divide-line">
        {rows.slice(0, limit).map((r) => (
          <Payment
            key={r.candidate_id + r.payment_id}
            candidate={r.candidate_id}
            id={r.payment_id}
            title={r.reference}
            review={r}
            reload={reload}
            showPerson={!candidate}
            inDocument={!!payment}
          />
        ))}
      </div>
      {rows.length > limit && (
        <Button size="sm" onClick={() => setLimit(limit + 5)}>
          {t("Show more payments")}
        </Button>
      )}
    </Section>
  );
}
