import type { RoutineCheck } from "@/contracts";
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
