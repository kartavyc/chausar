import type { UseQueryResult } from "@tanstack/react-query";
import { useRef, useState } from "react";
import type { Input as OpInput, Output, Workspace } from "@/contracts";
import { type EngineError, useAction, useHasAll, useOp, useStatus, useWorkspace } from "@/engine";
import { t } from "@/i18n";
import { Button, Dialog, ErrorNote, Field, Input, Load, Section, Select, minorDigits, toast } from "@/kit";
import { useCan } from "@/shell/role";
import { Link } from "@/shell/router";
import { formatSpendingAmount, parseSpendingAmount, spendingAmountText } from "./spending-limit-money";

type View = Output<"permissions.spending_limit">;
type Limit = NonNullable<OpInput<"permissions.set_spending_limit">["limit"]>;
type Review = { kind: "edit" | "clear"; original: View };

const currencies = ["INR", "USD", "EUR", "GBP", "ILS", "CAD", "AUD", "JPY", "KWD"];
const periods = {
  day: "Every day",
  week: "Every week",
  month: "Every month",
  none: "Never resets",
} satisfies Record<Limit["period"], string>;

export function SpendingLimitSection() {
  const supported = useHasAll(["permissions.spending_limit", "permissions.set_spending_limit"]);
  const online = useStatus().state === "online";
  const me = useOp("people.me", {}, { topics: ["devices", "workspaces"] });
  const workspace = useWorkspace();
  if (!supported || !online || me.error || me.data?.host_owner !== true) return null;
  return <SpendingLimit key={workspace.id} workspace={workspace} />;
}

function SpendingLimit({ workspace }: { workspace: Workspace }) {
  const query = useOp("permissions.spending_limit", {}, { topics: ["settings", "receipts"], every: 60_000 });
  const [review, setReview] = useState<Review>();
  const media = [
    "content.assets",
    "content.projects",
    "content.generations",
    "content.spend",
    "content.paid_limit",
  ] as const;
  const can = useCan();
  const showMedia = useHasAll(media) && media.every(can);

  return (
    <Section title={t("Spending limit")}>
      <p className="max-w-prose text-sm text-fg2">
        {t(
          "This account limit covers browser checkout payments and paid connector actions across all workspaces.",
        )}{" "}
        {t(
          "AI fees, subscriptions and customer payments are excluded. Paid pictures and videos have separate limits.",
        )}
        {showMedia && (
          <>
            {" "}
            <Link to="/content?view=generations" className="underline underline-offset-2">
              {t("Review media limits")}
            </Link>
          </>
        )}
      </p>
      {query.error ? (
        <ErrorNote error={query.error} onRetry={() => void query.refetch()} />
      ) : (
        <Load query={query} rows={2}>
          {(view) =>
            view.workspace_id !== workspace.id ? (
              <ErrorNote
                error={{ message: t("Could not verify the spending limit for this workspace.") }}
                onRetry={() => void query.refetch()}
              />
            ) : (
              <div className="grid max-w-lg gap-3 pt-4">
                <LimitSummary view={view} />
                <div className="flex flex-wrap gap-2">
                  <Button
                    size="sm"
                    disabled={query.isFetching}
                    onClick={() => setReview({ kind: "edit", original: view })}
                  >
                    {view.limit ? t("Edit spending limit") : t("Set spending limit")}
                  </Button>
                  {view.limit && (
                    <Button
                      size="sm"
                      kind="ghost"
                      disabled={query.isFetching}
                      onClick={() => setReview({ kind: "clear", original: view })}
                    >
                      {t("Clear spending limit")}
                    </Button>
                  )}
                </div>
              </div>
            )
          }
        </Load>
      )}
      {review && (
        <LimitReview review={review} query={query} workspace={workspace} close={() => setReview(undefined)} />
      )}
    </Section>
  );
}

function LimitSummary({ view }: { view: View }) {
  const { limit } = view;
  if (!limit) return <p>{t("No spending limit set")}</p>;
  return (
    <>
      <p className="font-medium nums">{formatSpendingAmount(limit.amount)}</p>
      <p className="text-sm text-fg2">
        {t("{period} · {zone}", { period: t(periods[limit.period]), zone: limit.timezone })}
      </p>
      <dl className="grid grid-cols-3 gap-3 rounded-lg border border-line p-3">
        {(
          [
            [t("Spent"), view.spent],
            [t("Pending"), view.reserved],
            [t("Available"), view.remaining],
          ] as const
        ).map(([label, amount]) => (
          <div key={label} className="min-w-0">
            <dt className="text-sm text-fg2">{label}</dt>
            <dd className="font-medium nums wrap-anywhere">
              {amount == null ? t("Unavailable") : formatSpendingAmount(amount)}
            </dd>
          </div>
        ))}
      </dl>
      <p className="text-sm text-mute">
        {t("Pending amounts are set aside and reduce what is available.")}{" "}
        {t(
          "A checkout counts as spent when the browser presses the payment button, even if the shop later declines it.",
        )}
      </p>
    </>
  );
}

function LimitReview({
  review,
  query,
  workspace,
  close,
}: {
  review: Review;
  query: UseQueryResult<View, EngineError>;
  workspace: Workspace;
  close: () => void;
}) {
  const { original } = review;
  const previous = original.limit;
  const clearing = review.kind === "clear";
  const [text, setText] = useState(() => (previous ? spendingAmountText(previous.amount) : ""));
  const [currency, setCurrency] = useState(
    previous?.amount.currency ?? (currencies.includes(workspace.currency) ? workspace.currency : "INR"),
  );
  const [period, setPeriod] = useState<Limit["period"]>(previous?.period ?? "month");
  const [zone, setZone] = useState(previous?.timezone ?? workspace.timezone);
  const save = useAction("permissions.set_spending_limit", { quiet: true });
  const sending = useRef(false);
  const amountField = useRef<HTMLInputElement>(null);
  const cancelButton = useRef<HTMLButtonElement>(null);
  const amount = parseSpendingAmount(text, currency);
  const timezone = zone.trim();
  const validZone = isTimeZone(timezone);
  const current = query.data;
  const workspaceMatches = current?.workspace_id === original.workspace_id;
  const stale =
    (workspaceMatches && current.revision !== original.revision) || save.error?.code === "conflict";
  const blocked = stale || !workspaceMatches || !!query.error || query.isFetching;
  const next = clearing ? null : amount && validZone ? { amount, period, timezone } : undefined;
  const decimals = minorDigits(currency);

  function submit() {
    if (blocked || next === undefined || sending.current) return;
    sending.current = true;
    save.mutate(
      { workspace_id: original.workspace_id, revision: original.revision, limit: next },
      {
        onSuccess: () => {
          close();
          toast(clearing ? t("Spending limit cleared") : t("Spending limit saved"));
        },
        onSettled: () => {
          sending.current = false;
          void query.refetch();
        },
      },
    );
  }

  const action = clearing ? t("Clear spending limit") : t("Save spending limit");
  return (
    <Dialog
      open
      title={
        clearing ? t("Clear spending limit?") : previous ? t("Edit spending limit") : t("Set spending limit")
      }
      about={
        clearing ? t("This removes the spending ceiling across all workspaces on this account.") : undefined
      }
      width="sm"
      onOpenChange={(open) => !open && !sending.current && close()}
      onOpenAutoFocus={(event) => {
        const target = clearing ? cancelButton.current : amountField.current;
        if (target) {
          event.preventDefault();
          target.focus();
        }
      }}
      actions={
        <>
          <Button ref={cancelButton} disabled={save.isPending} onClick={close}>
            {t("Cancel")}
          </Button>
          <Button
            kind={clearing ? "danger" : "primary"}
            busy={save.isPending}
            disabled={blocked || next === undefined}
            onClick={submit}
          >
            {action}
          </Button>
        </>
      }
    >
      <div className="grid gap-4">
        {clearing && previous && <p className="nums">{formatSpendingAmount(previous.amount)}</p>}
        {!clearing && (
          <>
            <Field
              label={t("Amount")}
              hint={
                decimals === 0
                  ? t("Enter a whole number.")
                  : t("Use a decimal point and up to {n} decimal places.", { n: decimals })
              }
              error={
                text && !amount ? (
                  <>
                    {decimals === 0
                      ? t("Enter a positive whole number.")
                      : t("Enter a positive amount with up to {n} decimal places.", { n: decimals })}
                  </>
                ) : undefined
              }
            >
              <Input
                ref={amountField}
                inputMode={decimals ? "decimal" : "numeric"}
                autoComplete="off"
                value={text}
                disabled={save.isPending}
                onChange={(e) => setText(e.target.value)}
              />
            </Field>
            <Field label={t("Currency")}>
              <Select
                value={currency}
                options={currencies.map((value) => ({ value, label: value }))}
                disabled={save.isPending}
                onChange={setCurrency}
              />
            </Field>
            <Field label={t("When it resets")}>
              <Select
                value={period}
                options={(Object.keys(periods) as Limit["period"][]).map((value) => ({
                  value,
                  label: t(periods[value]),
                }))}
                disabled={save.isPending}
                onChange={setPeriod}
              />
            </Field>
            <Field
              label={t("Time zone")}
              hint={t(
                "The limit keeps this time zone. Enter a name such as Asia/Kolkata. Weeks start on Monday.",
              )}
              error={
                zone && !validZone ? <>{t("Enter a time zone such as Asia/Kolkata or UTC.")}</> : undefined
              }
            >
              <Input
                autoComplete="off"
                spellCheck={false}
                value={zone}
                disabled={save.isPending}
                onChange={(e) => setZone(e.target.value)}
              />
            </Field>
            {period === "none" && (
              <p className="text-sm text-fg2">
                {t("A limit that never resets counts spending from when it is enabled.")}
              </p>
            )}
          </>
        )}
        {stale && (
          <p role="alert">
            {t(
              "The spending limit changed. Close this review and check the current limit before trying again.",
            )}
          </p>
        )}
        {!workspaceMatches && !query.error && !query.isFetching && (
          <p role="alert">{t("Could not verify the spending limit for this workspace.")}</p>
        )}
        {query.error && <ErrorNote error={query.error} onRetry={() => void query.refetch()} />}
        {save.error && !stale && !query.error && <ErrorNote error={save.error} />}
      </div>
    </Dialog>
  );
}

function isTimeZone(timezone: string): boolean {
  // Intl also accepts numerical offsets, which do not follow an IANA zone's clock changes.
  if (!/^[a-z]/i.test(timezone)) return false;
  try {
    new Intl.DateTimeFormat("en", { timeZone: timezone });
    return true;
  } catch {
    return false;
  }
}
