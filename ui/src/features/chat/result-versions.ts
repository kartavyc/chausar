import type { ReadOut } from "@/contracts";
import type { Result } from "./results";

export type FileResult = Extract<Result, { kind: "file" }> & { file: { version: number } };

// Only offer text revisions already recorded in this chat. Reposting or moving
// one revision doesn't create a second version. Prefer its original save.
export function textVersions(items: Result[], id: string) {
  const versions = new Map<number, FileResult>();
  const conflicts = new Set<number>();
  for (const item of items) {
    if (item.kind !== "file" || item.file.file_id !== id || !/^file_[\w-]+$/.test(id)) continue;
    const { version, mime, size, sha256 } = item.file;
    if (
      version == null ||
      !Number.isSafeInteger(version) ||
      version < 1 ||
      !Number.isSafeInteger(size) ||
      size < 0 ||
      !/^(?:text\/.*|application\/(?:json|xml|yaml|toml)|image\/svg\+xml)$/.test(mime)
    )
      continue;
    const prior = versions.get(version);
    if (
      (sha256 != null && !/^[a-f0-9]{64}$/.test(sha256)) ||
      (prior && (size !== prior.file.size || (sha256 && prior.file.sha256 && sha256 !== prior.file.sha256)))
    ) {
      conflicts.add(version);
      continue;
    }
    if (!prior || (prior.action !== "save" && (item.action === "save" || item.at < prior.at))) {
      versions.set(version, {
        ...item,
        file: { ...item.file, version, sha256: sha256 ?? prior?.file.sha256 },
      });
    } else if (sha256 && !prior.file.sha256) {
      versions.set(version, { ...prior, file: { ...prior.file, sha256 } });
    }
  }
  return [...versions.values()]
    .filter((v) => !conflicts.has(v.file.version))
    .sort((a, b) => b.file.version - a.file.version);
}

export function versionKey(item: FileResult) {
  const { file_id, version, sha256, size } = item.file;
  return JSON.stringify([item.key, file_id, version, sha256, size]);
}

// files.read returns historical metadata and today's availability flags.
// Never interpret a failed read, missing text or partial response as an empty file.
export function checkedText(ws: string, item: FileResult, read: ReadOut) {
  const { file, text } = read;
  if (
    file.workspace_id !== ws ||
    file.id !== item.file.file_id ||
    file.version !== item.file.version ||
    file.state !== "live" ||
    file.draft ||
    file.missing?.length ||
    file.withheld != null ||
    file.size !== item.file.size ||
    (item.file.sha256 && file.sha256 !== item.file.sha256) ||
    typeof text !== "string" ||
    read.note ||
    text.includes("\0") ||
    new TextEncoder().encode(text).length !== file.size
  )
    return null;
  return text;
}
