import { CalendarRange, ClipboardCheck, Target } from "lucide-react";
import type { Plan } from "@/contracts";
import type { PlanStep } from "@/features/home/continue-plan";
import { t, tn } from "@/i18n";
import { Button, Status, when } from "@/kit";
import { Link } from "@/shell/router";

/** Only on Plans, never in the Home shortcut. Show what the plan actually proposes,
 * not forecast revenue or invented examples. Full approval still lives in SwitchOn. */
export function ReadyPlan({ plan, step }: { plan: Plan; step: PlanStep }) {
  const { first_task: first, week = [], parts } = plan.body;
  const agents = parts?.agents?.length ?? 0;
  const routines = parts?.routines?.length ?? 0;
  const scope = [
    agents && tn(agents, "1 agent", "{n} agents"),
    routines && tn(routines, "1 routine", "{n} routines"),
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <section
      aria-label={t("Your earning plan")}
      className="mb-6 rounded-xl border border-line bg-surface p-5 narrow:p-4"
    >
      <div className="mb-3 flex flex-wrap items-center justify-between gap-2 text-sm text-mute">
        <Status tone="needs">{t("Ready to switch on")}</Status>
        <span>{when(plan.updated_at)}</span>
      </div>
      <h2 className="text-xl font-semibold tracking-tight wrap-anywhere">
        <Link className="hover:underline" to={"/plans/" + encodeURIComponent(plan.id)}>
          {plan.body.title || t("Plan")}
        </Link>
      </h2>
      {first && (
        <div className="my-5 flex gap-3 rounded-lg bg-inner p-4">
          <ClipboardCheck aria-hidden size={18} className="mt-0.5 shrink-0 text-accent-text" />
          <div className="min-w-0 space-y-1 wrap-anywhere">
            <p className="text-sm text-fg2">{t("First result after switching on")}</p>
            <p className="font-semibold">{first.outcome || first.title}</p>
            {first.agent && (
              <p className="text-sm text-fg2">{t("Assigned to {name}", { name: first.agent })}</p>
            )}
          </div>
        </div>
      )}
      {Boolean(week.length) && (
        <div className="my-4 flex gap-3">
          <Target aria-hidden size={17} className="mt-0.5 shrink-0 text-fg2" />
          <div className="min-w-0 flex-1">
            <h3 className="mb-1 font-medium">{t("Weekly targets")}</h3>
            {week.map((goal) => (
              <div key={goal.what} className="flex justify-between gap-4 py-1 text-fg2">
                <span className="wrap-anywhere">{goal.what}</span>
                <span className="nums font-medium text-fg">{goal.target}</span>
              </div>
            ))}
          </div>
        </div>
      )}
      {scope && (
        <div className="mb-4 flex items-center gap-3 text-fg2">
          <CalendarRange size={17} aria-hidden className="shrink-0" />
          <span>{scope}</span>
        </div>
      )}
      <div className="flex flex-wrap items-center gap-3 border-t border-line pt-4">
        <p className="min-w-0 flex-[1_1_16rem] text-sm text-fg2">
          {t("Review what starts automatically before switching on. Nothing starts by opening this plan.")}
        </p>
        <Button asChild kind="primary">
          <Link to={step.to}>{step.action}</Link>
        </Button>
      </div>
    </section>
  );
}
