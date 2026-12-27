/** A month worked out, always beside the same month with half the customers, and what each figure stands on. */
import type {
  Money,
  PlanAmount,
  PlanClaim,
  PlanCost,
  PlanCount,
  PlanFigures,
  PlanMonth,
  PlanSums,
} from "@/contracts";
import { t } from "@/i18n";
import { Status, cx, money } from "@/kit";
import { hours, warning } from "./words";

export function Sums({ sums }: { sums: PlanSums }) {
  const { month, half, goal } = sums;
  const rows: [string, (m: PlanMonth) => string, boolean?][] = [
    [t("Customers"), (m) => String(m.customers)],
    [t("Comes in"), (m) => money(m.income)],
    [t("Costs"), (m) => money(m.costs)],
    [t("Left for you, before tax"), (m) => money(m.left), true],
    [t("Your hours"), (m) => hours(m.hours_tenths)],
    [t("Left for each hour"), (m) => (m.an_hour ? money(whole(m.an_hour)) : t("None"))],
  ];
  return (
    <>
      <table className="nums w-full border-collapse text-left">
        <thead>
          <tr className="border-b border-line text-sm text-mute">
            <th className="py-2 pr-3 font-normal">{t("In a month")}</th>
            <th className="py-2 pl-3 text-right font-normal">{t("As planned")}</th>
            <th className="py-2 pl-3 text-right font-normal">{t("With half the customers")}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(([name, get, strong]) => (
            <tr key={name} className={cx("border-b border-line", strong && "font-semibold")}>
              <th scope="row" className="py-2 pr-3 font-[inherit]">
                {name}
              </th>
              <td className="py-2 pl-3 text-right">{get(month)}</td>
              <td className="py-2 pl-3 text-right">{get(half)}</td>
            </tr>
          ))}
        </tbody>
      </table>
      {goal && (
        <p className="mt-3">
          {goal.customers
            ? t("You want {wanted} a month. That takes {n} customers a month.", {
                wanted: money(goal.wanted),
                n: goal.customers,
              })
            : t("You want {wanted} a month. At these figures no number of customers brings that.", {
                wanted: money(goal.wanted),
              })}
        </p>
      )}
      {sums.warnings.length > 0 && (
        <ul className="mt-3 flex flex-col gap-1.5">
          {sums.warnings.map((w) => (
            <li key={w.kind}>
              <Status tone="needs" className="items-start whitespace-normal! [&>svg]:mt-0.5">
                {warning(w)}
              </Status>
            </li>
          ))}
        </ul>
      )}
      <p className="mt-3 text-sm text-mute">
        {t("These are sums over assumptions, not a promise of income.")}
      </p>
    </>
  );
}

type Grounds = Pick<PlanAmount, "basis" | "claim" | "why">;
function ground(g: Grounds, claims: PlanClaim[]): string {
  const from = g.claim ? claims[g.claim - 1] : undefined;
  if (g.basis === "person") return t("you said it");
  if (g.basis === "source") return from?.title || t("from a page we read");
  return t("our estimate");
}

/** The assumptions one by one, each with where it is from. */
export function Assumed({ figures: f, claims }: { figures: PlanFigures; claims: PlanClaim[] }) {
  const of = (a: PlanAmount | PlanCost) => amount(a.amount, f.currency);
  const count = (name: string, c: PlanCount | null | undefined) =>
    c ? [{ name, value: String(c.number), on: c as Grounds }] : [];
  const costs = (all: PlanCost[] | undefined, when: string) =>
    (all ?? []).map((c) => ({ name: `${c.what}, ${when}`, value: of(c), on: c as Grounds }));
  const rows = [
    { name: t("What one customer pays"), value: of(f.price), on: f.price as Grounds },
    ...count(t("Customers in a month"), f.customers),
    ...count(t("Your hours for one customer"), f.hours_each),
    ...count(t("Your other hours in a month"), f.hours_other),
    ...costs(f.costs_each, t("for each customer")),
    ...costs(f.costs_monthly, t("every month")),
    ...costs(f.costs_start, t("once, to start")),
  ];
  return (
    <ul className="divide-y divide-line border-y border-line">
      {rows.map((r, i) => (
        <li key={i} className="flex items-baseline gap-3 py-2">
          <span className="min-w-0 flex-1">
            {r.name}
            <span className="block text-sm text-mute">
              {[ground(r.on, claims), r.on.why].filter(Boolean).join(": ")}
            </span>
          </span>
          <span className="nums shrink-0">{r.value}</span>
        </li>
      ))}
    </ul>
  );
}
/** An amount as it was typed, shown as money. */
export function amount(typed: string | number, currency = "INR"): string {
  const n = Number(typed);
  if (!Number.isFinite(n)) return String(typed);
  return money({ minor: Math.round(n * minorOf(currency)), currency });
}
const minorOf = (currency: string) =>
  10 **
  (new Intl.NumberFormat("en", { style: "currency", currency }).resolvedOptions().maximumFractionDigits ?? 2);
/** An hour's worth follows from guesses, so paise would only pretend to be exact. */
const whole = (m: Money): Money => ({
  ...m,
  minor: Math.round(m.minor / minorOf(m.currency)) * minorOf(m.currency),
});

/** What is said about the market, each with the page it stands on. */
export function Claims({ claims }: { claims: PlanClaim[] }) {
  return (
    <ul className="divide-y divide-line border-y border-line">
      {claims.map((c, i) => (
        <li key={i} className="py-2.5">
          <p>{c.text}</p>
          <p className="mt-0.5 text-sm text-mute">
            {"“"}
            {c.quote}
            {"”"}
          </p>
          <p className="mt-0.5 text-sm">
            {c.source && /^https?:\/\//.test(c.source) ? (
              <a className="text-link underline" href={c.source} target="_blank" rel="noreferrer noopener">
                {c.title || c.source}
              </a>
            ) : (
              c.title || c.source
            )}
            {!c.checked && <span className="text-mute">, {t("could not be checked")}</span>}
          </p>
        </li>
      ))}
    </ul>
  );
}
