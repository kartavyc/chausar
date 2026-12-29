import type { RoutineLog, RoutineRow, Run, WorkflowSchedule } from "@/contracts";
import { whoOf } from "@/features/workflows/hands";
import { scheduleWords } from "@/features/workflows/words";
import { t, tn } from "@/i18n";
import { clock, date } from "@/kit/format";

type Names = { agent(id: string): string | undefined; workflow(id: string): string | undefined };

export function occurrence(at: number, zone?: string | null): string {
  const timeZone = zone ?? undefined;
  try {
    return [date(at, { timeZone }), clock(at, { timeZone }), zone].filter(Boolean).join(" ");
  } catch {
    // Older browsers may not know a time zone that the engine supports.
    return new Date(at).toISOString();
  }
}

export function scheduleLine(schedule: WorkflowSchedule | null | undefined, at: number) {
  const words = scheduleWords(schedule ?? undefined);
  const name =
    !schedule || schedule.at ? t("Scheduled") : words === t("On a schedule") ? schedule.cron : words;
  return [name, t("Due {time}", { time: occurrence(at, schedule?.timezone) })].filter(Boolean).join(" · ");
}

export function requestedBy(by: string | undefined, names: Names) {
  if (by === "owner") return t("Requested by the owner");
  if (by?.startsWith("agent:") || by?.startsWith("person:"))
    return t("Requested by {who}", { who: whoOf(by, names) });
  if (by?.startsWith("workflow:")) {
    const title = names.workflow(by.slice("workflow:".length));
    return title ? t("Requested by workflow “{name}”", { name: title }) : t("From another workflow");
  }
  if (by?.startsWith("system:")) return t("Started by Chausar");
  return t("Requester not recorded");
}

/** Only link to a conversation when the engine confirms the original requester. */
export function callerConversation(
  caller: string,
  by: string,
  workspace: string,
  run?: Pick<Run, "id" | "workspace_id" | "agent_id" | "conversation_id" | "kind">,
) {
  if (
    !run ||
    run.id !== caller ||
    run.workspace_id !== workspace ||
    by !== `agent:${run.agent_id}` ||
    !run.conversation_id
  )
    return;
  return {
    to: `/chat/${encodeURIComponent(run.conversation_id)}`,
    label: run.kind === "chat" ? t("Open the original chat") : t("See the conversation"),
  };
}

export function missedTimes(missed: number) {
  // Counting stops at 10,000 and may exclude the latest on-time slot.
  return missed >= 9999
    ? t("At least {n} missed times", { n: missed })
    : tn(missed, "1 missed time", "{n} missed times");
}

/** Use the open root, even if the latest history entry is a skipped time. */
export function currentRun(row: Pick<RoutineRow, "run_id" | "run_revision" | "revision">) {
  if (!row.run_id) return;
  return {
    to: `/workflows/runs/${encodeURIComponent(row.run_id)}`,
    notice:
      row.run_revision && row.run_revision !== row.revision
        ? t("This run started with an earlier version of the routine.")
        : t("A run is already in progress."),
  };
}

export function routineOrigin(log: RoutineLog, names: Names) {
  const p = log.provenance;
  if (log.outcome === "cutoff")
    return t("Deadline reached · {time}", { time: occurrence(log.due_at, p?.schedule?.timezone) });
  if (log.outcome === "completed" && p?.caller_run_id) return t("The agent reported success.");
  if (log.source === "test") return t("Test in a separate conversation");
  if (log.source === "manual" && p?.script === "request" && p.by === "owner" && !p.trial)
    return t("Requested by a local script");
  if (log.source !== "schedule") return requestedBy(p?.by, names);
  const missed = p?.missed ?? 0;
  let line = scheduleLine(p?.schedule, log.due_at);
  if (p?.script === "check" && p.by === "system:routines" && p.schedule && !p.trial) {
    if (log.run_id) line = t("Started by a scheduled script check") + " · " + line;
    else if (log.outcome === "quiet") line = t("The script found no work to do") + " · " + line;
  }
  if (missed > 0) {
    line += " · " + missedTimes(missed);
    if (p?.catch_up === "skip") line += " · " + t("Missed times left out");
    else if (log.run_id)
      line +=
        " · " +
        (log.outcome === "done" || log.outcome === "nothing_new"
          ? t("Caught up in one run")
          : t("One catch-up run started"));
  }
  if (log.run_id && p?.late_by_minutes && p.schedule && !p.schedule.at) {
    line +=
      " · " +
      t("Started {n} minutes late at {time}", {
        n: p.late_by_minutes,
        time: occurrence(log.at, p.schedule.timezone),
      });
  }
  return line;
}

export function handoffLine(step: NonNullable<RoutineLog["handoffs"]>[number]) {
  const name = step.iter ? `${step.title} (${step.iter})` : step.title;
  switch (step.reason) {
    case "failed":
      return t("Agent step “{name}” failed.", { name });
    case "earlier_failure":
      return t("“{name}” never started because an earlier step failed.", { name });
    case "path_not_taken":
      return t("“{name}” was on a path this run skipped.", { name });
    case "stopped":
      return t("The run stopped before “{name}” started.", { name });
    case "interrupted":
      return t("The run stopped during “{name}”.", { name });
  }
}
