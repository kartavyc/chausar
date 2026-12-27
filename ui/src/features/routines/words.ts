import type { RoutineAction, RoutineOutcome, RoutineRow } from "@/contracts";
import { t } from "@/i18n";
import { inTheWay, needsYou, scheduleWords } from "@/features/workflows/words";
import type { StateWords, Tone } from "@/kit";

export const TOPICS = ["routines", "workflow_runs", "workflow_steps"];
export const states: StateWords = {
  active: ["done", "On"],
  failing: ["trouble", "Not working"],
  paused: ["quiet", "Paused"],
  finished: ["quiet", "Finished"],
  removed: ["quiet", "Removed"],
};
export const outcomes: Record<RoutineOutcome, [Tone, string]> = {
  done: ["done", "Done"],
  completed: ["done", "Finished early"],
  cutoff: ["quiet", "Deadline reached"],
  failed: ["trouble", "Did not work"],
  stopped: ["quiet", "Stopped"],
  started: ["working", "Working on it"],
  nothing_new: ["quiet", "Nothing new"],
  quiet: ["done", "Done, nothing to tell"],
  skipped: ["quiet", "Left out"],
  missed: ["quiet", "Missed"],
};
/** What it does, in one line. */
export function doing(
  a: RoutineAction,
  names: {
    agent: (id: string) => string | undefined;
    workflow: (id: string) => string | undefined;
    tool: (n: string) => string | undefined;
  },
): string {
  if ("prompt" in a) {
    const who = a.agent_id && names.agent(a.agent_id);
    return who ? `${who}: ${a.prompt}` : a.prompt;
  }
  if ("workflow_id" in a) return names.workflow(a.workflow_id) ?? t("A workflow that was removed");
  return names.tool(a.op) ?? a.op;
}
/** When it comes round, in the reader's language where these words know the schedule; else as the engine says it. */
export function whenOf(r: Pick<RoutineRow, "schedule" | "when">): string {
  const said = scheduleWords(r.schedule);
  return said === t("On a schedule") || said === t("No time set") ? r.when : said;
}
/** What only the person can put right. Waiting for anything else is just part of the work. */
export const waits = (r: RoutineRow) => inTheWay(r.waits.find(needsYou));
