/**
 * The one card a chat shows for a routine it waits for. It follows that time through to its end,
 * in place, while the routine itself keeps reporting where it always does.
 */
import { ArrowUpRight, Clock } from "lucide-react";
import { useOp } from "@/engine";
import { t } from "@/i18n";
import { said } from "@/i18n/said";
import { Button, StateLabel, Time, type StateWords } from "@/kit";
import { openPanel } from "@/shell/panel";

export const routineCardWords: StateWords = {
  waiting: ["quiet", "Not started yet", Clock],
  running: ["quiet", "Running"],
  held: ["quiet", "Waiting", Clock],
  done: ["done", "Done"],
  failed: ["trouble", "Did not work"],
  stopped: ["quiet", "Stopped"],
  closed: ["quiet", "No longer waiting"],
};

export function RoutineCard({ id }: { id: string }) {
  const card = useOp(
    "runs.routine_card",
    { id },
    {
      topics: ["runs", "routines", "workflow_runs", "routine_cards"],
    },
  );
  const c = card.data;
  if (!c)
    return (
      <p className="my-2 max-w-xl rounded-lg border border-line px-3 py-2 text-sm text-mute" role="status">
        {card.isPending ? t("Loading…") : t("This routine could not be loaded.")}
      </p>
    );
  return (
    <section
      aria-label={c.title || t("Routine")}
      className="my-2 max-w-xl rounded-lg border border-line bg-surface p-3"
    >
      <header className="flex items-start gap-2">
        <div className="min-w-0 flex-1">
          <p className="text-xs text-mute">{t("Routine")}</p>
          <p className="font-medium wrap-anywhere">{c.title}</p>
        </div>
        <span role="status">
          <StateLabel state={c.status} words={routineCardWords} />
        </span>
        <Button size="sm" kind="ghost" onClick={() => openPanel("routine", c.routine_id)} className="-mr-1">
          {t("Open")}
          <ArrowUpRight size={14} className="text-mute" aria-hidden />
        </Button>
      </header>
      {c.paused ? (
        <p className="mt-2 text-sm text-fg2">{t("The routine is paused.")}</p>
      ) : (
        c.next_at && (
          <p className="mt-2 text-sm text-fg2">
            {t("Next")} <Time at={c.next_at} />
          </p>
        )
      )}
      {c.said && (
        <p className="mt-2 line-clamp-4 text-sm text-fg2 wrap-anywhere">
          {c.status === "failed" ? said(c.said) : c.said}
        </p>
      )}
    </section>
  );
}
