import type { ReadIn, ReadOut, RunCall, Source } from "@/contracts";
import type { FilePart } from "@/engine/types";

/** Only the engine's successful read behind this citation identifies the version. Reads saved
 * before files.read described the requested version carry the current file's details. */
export function citedFile(
  workspace: string,
  run: string,
  source: Source,
  calls: RunCall[],
): (FilePart & { version: number }) | undefined {
  if (source.kind !== "file" || source.by !== "chausar" || !source.id) return;
  const call = calls.find((c) => c.id === source.call_id && c.run_id === run);
  if (call?.name !== "files.read" || call.state !== "done") return;
  const input = call.input as ReadIn | null;
  const output = call.output as ReadOut | null;
  const file = output?.file;
  if (!input || input.api || !file || file.workspace_id !== workspace || file.id !== source.id) return;
  if (input.id && input.id !== file.id) return;
  if (!Number.isSafeInteger(file.version) || file.state !== "live") return;
  if (typeof output.text !== "string" && typeof output.base64 !== "string") return;
  const version = input.version ?? file.version;
  if (!Number.isSafeInteger(version) || version < 1 || version > file.version) return;
  return {
    type: "file",
    file_id: file.id,
    name: file.name,
    mime: file.mime,
    size: file.size,
    version,
    sha256: version === file.version ? file.sha256 : undefined,
  };
}
