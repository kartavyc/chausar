import type { RoutineCheck, RoutineLog, RoutineRow, WorkflowRunView } from "@/contracts";
import { t } from "@/i18n";

export const fileWatchOp = "files.watch_paths";

export function isFileWatch(check?: RoutineCheck | null): boolean {
  return check?.op?.trim() === fileWatchOp;
}

export function fileWatchText(check?: RoutineCheck | null): string {
  const paths = isFileWatch(check) ? check?.input?.paths : undefined;
  return Array.isArray(paths) ? paths.filter((path) => typeof path === "string").join("\n") : "";
}

export function fileWatchMissingNote(note: string): string | undefined {
  const prefix = "Missing files or folders: ";
  if (note.startsWith(prefix) && note.endsWith(".")) {
    return t("Missing files or folders: {names}.", { names: note.slice(prefix.length, -1) });
  }
}

export function fileWatchPaths(text: string): string[] {
  return text
    .split(/\r?\n/)
    .map((line) => line.trim().normalize("NFC"))
    .filter(Boolean);
}

export function fileWatchPathProblem(paths: string[]): string | undefined {
  if (paths.length < 1 || paths.length > 20) return t("Choose between 1 and 20 files or folders.");
  if (
    paths.some(
      (path) =>
        path.startsWith("~") ||
        /[\\<>:"|?*\p{Cc}]/u.test(path) ||
        path.split("/").some((part) => !part || /[ .]$/.test(part)),
    )
  )
    return t("Use paths inside the agent’s folder, with / between folders.");
  const keys = paths.map((path) => Array.from(path, (character) => character.toLowerCase()).join(""));
  if (new Set(keys).size !== paths.length) return t("Enter each path once.");
}

function scheduledChange(log: RoutineLog) {
  return (
    log.source === "schedule" &&
    log.run_id &&
    log.provenance?.by === "system:routines" &&
    log.provenance.schedule &&
    !log.provenance.trial
  );
}

function reason() {
  return t("A scheduled check found a change in the watched files or folders.");
}

// The list has no run input. Only attribute a matching saved revision here.
export function fileWatchReason(row: RoutineRow, log: RoutineLog) {
  if (
    isFileWatch(row.check) &&
    scheduledChange(log) &&
    log.routine_id === row.id &&
    row.revision &&
    log.provenance?.revision === row.revision
  )
    return reason();
}

// The opened root has its own evidence, even after the owner edits the routine.
// A manual start or a test can also carry a file mark without a change.
export function fileWatchRunReason(run: WorkflowRunView) {
  const log = run.routine_log;
  const input = run.input as { file_mark?: unknown } | null;
  if (
    log &&
    scheduledChange(log) &&
    run.mode === "live" &&
    !run.workflow_id &&
    !run.parent_step_id &&
    log.run_id === run.id &&
    run.root_run_id === run.id &&
    run.routine_id === log.routine_id &&
    run.cause.source === "schedule" &&
    run.cause.by === log.provenance?.by &&
    typeof input?.file_mark === "string" &&
    /^[0-9a-f]{64}$/.test(input.file_mark)
  )
    return reason();
}
