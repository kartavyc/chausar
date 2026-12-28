import { useEffect, useState } from "react";
import type { BillingConnection, BillingSnapshot, BillingAction } from "@/contracts";
import { asError, EngineError, useCall } from "@/engine";
import { t } from "@/i18n";
import { Button, count, full, money } from "@/kit";
import { reviewPage } from "./review";

type Props = { connection: BillingConnection; view: BillingSnapshot; onError: (e: EngineError) => void };

function Review({ action, connection, view, onError }: Props & { action: BillingAction }) {
  const call = useCall();
  const [pending, setPending] = useState<AbortController>();
  useEffect(() => () => pending?.abort(), [pending]);
  const [link, show] = useState<string>();
  const label = {
    checkout: t("Review plan"),
    manage: t("Manage subscription"),
    buy: t("Buy credits"),
    grant: t("Grant credits"),
    redeem: t("Redeem credits"),
    transfer: t("Move credits"),
    referrals: t("Referral details"),
    fallback: t("Review credit fallback"),
  }[action.kind];
  async function verify() {
    const controller = new AbortController();
    setPending(controller);
    try {
      const request = {
        connection: connection.id,
        revision: view.revision,
        kind: action.kind,
        plan: action.plan,
      };
      const result = await call("billing.review", request, controller.signal);
      const url = reviewPage(result, connection, request);
      if (!url)
        throw new EngineError({ code: "conflict", message: t("Refresh to check the billing account.") });
      show(url);
    } catch (e) {
      if (!controller.signal.aborted) onError(asError(e));
    }
  }
  return link ? (
    <Button size="sm" kind="primary" asChild>
      <a href={link} rel="noopener noreferrer" target="_blank">
        {t("Open provider · {action}", { action: label })}
      </a>
    </Button>
  ) : (
    <Button size="sm" busy={!!pending} onClick={() => void verify()}>
      {label}
    </Button>
  );
}

export function Details(props: Props) {
  const { view } = props;
  const status = {
    none: t("No subscription"),
    trial: t("Trial"),
    active: t("Active"),
    past_due: t("Payment overdue"),
    ending: t("Ends this period"),
    cancelled: t("Cancelled"),
    paused: t("Paused"),
  }[view.subscription];
  const fallback =
    view.fallback &&
    {
      off: t("Credit fallback is off."),
      available: t(
        "The provider offers credits when you reach a limit. Chausar will not switch automatically.",
      ),
      in_use: t("The provider reports that usage beyond the plan limit is drawing on credits."),
      exhausted: t("The provider reports that fallback credits have run out."),
    }[view.fallback];
  const actions = (...kinds: BillingAction["kind"][]) =>
    view.actions
      .filter((a) => kinds.includes(a.kind))
      .map((a) => <Review key={a.kind} {...props} action={a} />);
  const referral = view.referrals;
  return (
    <div className="space-y-6">
      <div className="space-y-2">
        <p className="text-sm text-fg2">{t("Provider report · {time}", { time: full(view.as_of) })}</p>
        <div className="flex flex-wrap gap-3 items-center justify-between">
          <h3 className="font-semibold">{status}</h3>
          {actions("manage")}
        </div>
        {view.period_end != null && <p>{t("Period ends {time}", { time: full(view.period_end) })}</p>}
        {view.actions.length > 0 && (
          <p className="text-fg2">
            {t(
              "Choose an option to check its link. Sign in and confirm any changes or charges on the provider’s site.",
            )}
          </p>
        )}
      </div>
      {view.plans.length > 0 && (
        <section>
          <h3 className="font-semibold">{t("Plans")}</h3>
          <ul className="divide-y divide-line">
            {view.plans.map((plan) => {
              const action = view.actions.find((a) => a.kind === "checkout" && a.plan === plan.id);
              const interval = { month: t("Monthly"), year: t("Yearly"), once: t("One time") }[plan.interval];
              return (
                <li key={plan.id} className="flex items-center justify-between flex-wrap gap-2 py-2">
                  <div className="min-w-0">
                    <p>
                      <bdi>{plan.name}</bdi>
                      {plan.commercial_service && (
                        <span className="ml-2 text-fg2">{t("Optional commercial service")}</span>
                      )}
                      {plan.id === view.current_plan && (
                        <span className="ml-2 text-accent-text">{t("Current plan")}</span>
                      )}
                    </p>
                    <p className="tabular-nums">
                      {money(plan.price, { exact: true })} · {interval}
                    </p>
                    <p className="text-sm text-fg2">
                      {plan.included_tax
                        ? t("Includes {tax} tax", { tax: money(plan.included_tax, { exact: true }) })
                        : t("Tax not reported")}
                    </p>
                  </div>
                  {action && <Review {...props} action={action} />}
                </li>
              );
            })}
          </ul>
        </section>
      )}
      <section className="space-y-2">
        <h3 className="font-semibold">{t("Usage and credits")}</h3>
        {view.usage.map((row, index) => (
          <div key={index} className="flex flex-wrap justify-between gap-1">
            <p className="tabular-nums">
              {row.limit == null
                ? count(row.used)
                : t("{used} of {limit}", { used: count(row.used), limit: count(row.limit) })}{" "}
              <bdi>{row.unit}</bdi>
            </p>
            {row.resets_at != null && (
              <p className="text-fg2">{t("Resets {time}", { time: full(row.resets_at) })}</p>
            )}
          </div>
        ))}
        <dl className="grid gap-3 sm:grid-cols-2">
          {(
            [
              ["personal_credits", t("Personal credits")],
              ["server_credits", t("Server credits")],
            ] as const
          ).map(([key, label]) => (
            <div key={key} className="rounded-lg bg-hover px-3 py-2">
              <dt className="text-sm text-fg2">{label}</dt>
              <dd className="text-lg font-medium tabular-nums">
                {view[key] == null ? t("Not reported") : count(view[key])}
              </dd>
            </div>
          ))}
        </dl>
        {fallback && (
          <p role="status" className="rounded-lg bg-accent-soft p-3 text-accent-text">
            {fallback}
          </p>
        )}
        <div className="flex flex-wrap gap-2">
          {actions("buy", "grant", "redeem", "transfer", "fallback")}
        </div>
      </section>
      {(referral || view.actions.some((a) => a.kind === "referrals")) && (
        <section className="space-y-2">
          <h3 className="font-semibold">{t("Referral rewards")}</h3>
          {referral && (
            <>
              <p>{t("Referral code · {code}", { code: referral.code })}</p>
              <p>
                {t("Joined · {joined} · Credits earned · {earned}", {
                  joined: count(referral.joined),
                  earned: count(referral.earned_credits),
                })}
              </p>
            </>
          )}
          {actions("referrals")}
        </section>
      )}
      <section>
        <h3 className="font-semibold">{t("Recent transactions")}</h3>
        {view.transactions.length === 0 && (
          <p className="mt-2 text-fg2">{t("The provider returned no transactions.")}</p>
        )}
        <ul className="divide-y divide-line">
          {view.transactions.map((tx) => (
            <li key={tx.id} className="flex flex-wrap justify-between gap-2 py-2">
              <div className="min-w-0">
                <p>
                  <bdi>{tx.description}</bdi>
                </p>
                <p className="text-sm text-fg2">
                  {full(tx.at)} · {tx.balance === "personal" ? t("Personal credits") : t("Server credits")}
                </p>
              </div>
              <div className="tabular-nums">
                {tx.amount && <p>{money(tx.amount, { exact: true, sign: true })}</p>}
                {tx.credits != null && <p>{t("{n} credits", { n: count(tx.credits) })}</p>}
              </div>
            </li>
          ))}
        </ul>
      </section>
    </div>
  );
}
