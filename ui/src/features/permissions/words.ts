import type { Limits, Policy } from "@/contracts";
import { locale, t } from "@/i18n";
import { date, money } from "@/kit";

export const hour = (h: number) =>
  new Intl.DateTimeFormat(locale(), {
    hour: "numeric",
    hour12: true,
    ...(locale().startsWith("hi") && { dayPeriod: "short" }),
  }).format(new Date(2026, 0, 1, h % 24));
/** Limits as short phrases, none when there are none. */
export function limitsOf(l: Limits): string[] {
  return [
    l.max_each && t("up to {amount} each time", { amount: money(l.max_each) }),
    l.max_per_day && t("up to {amount} a day", { amount: money(l.max_per_day) }),
    l.max_per_month && t("up to {amount} a month", { amount: money(l.max_per_month) }),
    l.count_per_day && t("up to {n} a day", { n: l.count_per_day }),
    l.hours && t("between {from} and {to}", { from: hour(l.hours[0]), to: hour(l.hours[1]) }),
    l.expires_at && t("until {day}", { day: date(l.expires_at) }),
  ].filter((x): x is string => Boolean(x));
}

/** Who and what a permission covers, beyond what its title already says. */
export function scopeOf(p: Policy, nameOf: (id: string) => string | undefined): string[] {
  const s = p.scope;
  return [
    s.agent_ids?.map((id) => nameOf(id) ?? t("an agent no longer here")).join(", "),
    s.recipients?.length && t("to {who}", { who: s.recipients.join(", ") }),
  ].filter((x): x is string => Boolean(x));
}

/** The decision log keeps who acted as text: `agent:agt_1`, `owner`, `workflow:wf_1`. */
export function actorName(actor: string, nameOf: (id: string) => string | undefined): string {
  const [kind, id] = actor.split(/:(.*)/);
  if (kind === "agent") return nameOf(id ?? "") ?? t("An agent");
  if (kind === "workflow") return t("A workflow");
  if (kind === "owner") return t("You");
  return "Chausar";
}
