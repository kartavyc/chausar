import { Quote, RotateCcw } from "lucide-react";
import { use, useState } from "react";
import { t } from "@/i18n";
import { Button, Field, Input, cx, minorDigits, money, count, percent } from "@/kit";
import { calculate, type Assumptions } from "./business-data";
import { AddQuote } from "./quote-context";

type Props = { title: string; currency: string; inputs: Assumptions };
export default function Offer({ title, currency, inputs }: Props) {
  const [form, set] = useState(inputs);
  const add = use(AddQuote);
  const { result: r, invalid } = calculate(form, currency);
  const fmt = (minor: number) => money({ minor, currency });
  const changed = (Object.keys(form) as Array<keyof Assumptions>).some((k) => form[k] !== inputs[k]);
  const labels = {
    price: t("Price per order"),
    cost: t("Cost per order"),
    fixed: t("Monthly fixed costs"),
    orders: t("Expected orders"),
    capacity: t("Monthly capacity"),
  };
  const field = (k: keyof Assumptions) => {
    const count = k === "orders" || k === "capacity";
    return (
      <Field
        key={k}
        label={labels[k]}
        error={
          invalid.has(k)
            ? count
              ? t("Enter a whole number from 0 to 99,999.")
              : t("Enter up to 7 digits before the decimal and {n} after it.", { n: minorDigits(currency) })
            : undefined
        }
      >
        <Input
          inputMode={count ? "numeric" : "decimal"}
          className="nums"
          maxLength={16}
          value={form[k]}
          onChange={(e) => set({ ...form, [k]: e.target.value })}
        />
      </Field>
    );
  };
  const coverage =
    r &&
    (r.contribution < 0
      ? t("Every order adds a loss of {amount}.", { amount: fmt(-r.contribution) })
      : r.minimum == null
        ? r.fixed
          ? t("No order contributes to fixed costs.")
          : t("Every order breaks even.")
        : r.minimum > r.capacity
          ? t("Break-even needs {n} orders, above capacity.", { n: count(r.minimum) })
          : r.minimum === 0
            ? t("No fixed costs to cover.")
            : t("Orders to break even · {n}", { n: count(r.minimum) }));
  const minimum =
    r?.coverPrice != null
      ? t("Price to cover these costs · {amount}", { amount: fmt(r.coverPrice) })
      : undefined;
  const label = t("Monthly estimate · {currency}", { currency });
  const net = t("After costs");
  const taken = r && t("Orders filled · {n}", { n: count(r.filled) });
  const missed =
    r && r.filled < r.orders ? t("Over capacity by {n}", { n: count(r.orders - r.filled) }) : undefined;
  const factors = Object.keys(labels) as Array<keyof Assumptions>;
  const quote = () => {
    if (!add || !r) return;
    add(
      [
        title,
        label,
        ...factors.map(
          (k) => labels[k] + " · " + (k === "orders" || k === "capacity" ? count(r[k]) : fmt(r[k])),
        ),
        taken,
        missed,
        t("Revenue") + " · " + fmt(r.revenue),
        t("Total costs") + " · " + fmt(r.expenses),
        net + " · " + fmt(r.net),
        coverage,
        minimum,
      ]
        .filter(Boolean)
        .join("\n"),
    );
  };
  return (
    <div className="space-y-3 @container">
      <div className="flex flex-wrap items-center justify-between gap-2 text-sm text-fg2">
        {label}
        <Button kind="ghost" size="sm" icon={RotateCcw} disabled={!changed} onClick={() => set(inputs)}>
          {t("Reset figures")}
        </Button>
      </div>
      {r ? (
        <div className="space-y-3 rounded-lg bg-inner p-3.5 nums" aria-live="polite">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div>
              <div className="text-sm text-fg2">{net}</div>
              <strong
                className={cx("text-2xl font-semibold tracking-tight", r.net < 0 ? "text-fail" : "text-fg")}
              >
                {fmt(r.net)}
              </strong>
              {r.revenue > 0 && (
                <span className="ml-2 text-sm text-fg2">
                  {t("{margin} margin", { margin: percent(r.net / r.revenue, 1) })}
                </span>
              )}
            </div>
            <div className="text-sm @sm:text-right">
              <div>{taken}</div>
              {missed && <div className="font-medium text-fail">{missed}</div>}
            </div>
          </div>
          {[
            { name: t("Revenue"), value: r.revenue, color: "bg-accent" },
            { name: t("Total costs"), value: r.expenses, color: "bg-fg2" },
          ].map((s) => (
            <div key={s.name} className="space-y-1">
              <div className="flex flex-wrap justify-between gap-1 text-sm">
                <span>{s.name}</span>
                <span>{fmt(s.value)}</span>
              </div>
              <div aria-hidden className="h-1.5 overflow-hidden rounded-full bg-line">
                <div
                  className={cx("h-full rounded-full", s.color)}
                  style={{ width: (100 * s.value) / Math.max(1, r.revenue, r.expenses) + "%" }}
                />
              </div>
            </div>
          ))}
          <div className="space-y-1 border-t border-line pt-2 text-sm">
            <p
              className={
                r.contribution < 0 || (r.minimum == null ? r.fixed > 0 : r.minimum > r.capacity)
                  ? "text-fail"
                  : ""
              }
            >
              {coverage}
            </p>
            {minimum && <p>{minimum}</p>}
          </div>
        </div>
      ) : (
        <p role="status" className="text-sm text-fg2">
          {t("Check the figures below to see an estimate.")}
        </p>
      )}
      <div className="grid grid-cols-1 gap-3 @[18rem]:grid-cols-2 @[32rem]:grid-cols-3">
        {factors.map(field)}
      </div>
      <div className="flex flex-wrap items-center gap-2">
        <p className="min-w-[9rem] flex-1 text-sm text-mute">
          {t("Only entered costs count. Changes stay here until you quote them.")}
        </p>
        {add && (
          <Button size="sm" icon={Quote} disabled={!r} onClick={quote}>
            {t("Quote estimate in draft")}
          </Button>
        )}
      </div>
    </div>
  );
}
