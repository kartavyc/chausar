import type { InstanceRoutine } from "@/contracts";
import { scheduleWords } from "@/features/workflows/words";
import { t, tn } from "@/i18n";

export function RoutineText({ item }: { item: InstanceRoutine }) {
  const { schedule } = item;
  const exact = schedule.every ?? schedule.cron ?? schedule.crons?.join(" · ");
  return (
    <div className="min-w-0 text-sm wrap-anywhere">
      <p>
        {t("Ask {name} · {when} · {zone}", {
          name: item.agent_name,
          when: scheduleWords(schedule),
          zone: schedule.timezone,
        })}
      </p>
      <p className="font-mono text-fg2" dir="ltr">
        {exact}
      </p>
      <p dir="auto" className="whitespace-pre-wrap">
        {item.prompt}
      </p>
      {item.quiet && <p className="text-fg2">{t("Only report when there is an update.")}</p>}
    </div>
  );
}

export function RoutineNotice({ skipped }: { skipped?: number | null }) {
  if (skipped == null) return null;
  return (
    <div className="text-sm text-fg2">
      {skipped > 0 && <p>{tn(skipped, "1 routine was left out.", "{n} routines were left out.")}</p>}
      <p>
        {t(
          "The ZIP can hold up to 500 recurring prompts written by the owner for these agents. It skips suspected secrets, checks, scripts, one-time tasks, custom policies, linked chats, accounts and other actions.",
        )}
      </p>
      <p>
        {t(
          "Choose routines separately with their agents. They arrive paused and run only after you switch them on.",
        )}
      </p>
    </div>
  );
}
