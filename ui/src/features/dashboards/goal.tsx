import type { MoneyGoal } from "@/contracts";
import { t } from "@/i18n";
import { Progress, money } from "@/kit";

/** The money goal as a slim bar, with the figures in words. */
export function GoalLine({ g }: { g: MoneyGoal }) {
  const cur = g.currency;
  const m = (minor: number) => money({ minor, currency: cur });
  if (!g.goal_minor)
    return (
      <p className="text-fg2">
        {t("{paid} paid and {owed} owed this month. No goal set.", {
          paid: m(g.paid.minor),
          owed: m(g.owed.minor),
        })}
      </p>
    );
  return (
    <div className="flex flex-col gap-2">
      <Progress value={g.paid.minor} soon={g.owed.minor} of={g.goal_minor} label={t("Towards the goal")} />
      <p className="nums text-fg2">
        {t("{paid} paid and {owed} owed of {goal}.", {
          paid: m(g.paid.minor),
          owed: m(g.owed.minor),
          goal: m(g.goal_minor),
        })}{" "}
        {g.paid.minor >= g.goal_minor
          ? t("Goal reached.")
          : g.to_go_minor > 0
            ? t("{left} to go.", { left: m(g.to_go_minor) })
            : t("Reached once what is owed comes in.")}
      </p>
    </div>
  );
}
