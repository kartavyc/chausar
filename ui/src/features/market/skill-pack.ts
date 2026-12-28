import type { Skill, SkillSave, SkillVersion } from "@/contracts";
import { asError } from "@/engine";
import { t } from "@/i18n";
import { readSkill, type ImportPlan, type SkillFolder } from "./skill-file";

export const fileSkillOrigin = "skill-file";
type VersionedSkill = Skill & { current: SkillVersion };

export type PackEntry = { folder: string } & ({ plan: ImportPlan } | { error: string });

export async function readPack(folders: SkillFolder[]): Promise<PackEntry[]> {
  const files = new Set(folders.flatMap((folder) => [...folder.files, ...(folder.shared?.values() ?? [])]));
  const bytes = Array.from(files).reduce((sum, file) => sum + file.size, 0);
  if (bytes > 16_000_000)
    throw new Error(t("This pack is over 16 MB. Review one folder at a time or choose a smaller pack."));
  const entries: PackEntry[] = [];
  for (const folder of folders) {
    try {
      entries.push({ folder: folder.name, plan: await readSkill(folder.files, folder) });
    } catch (e) {
      entries.push({
        folder: folder.name,
        error: e instanceof Error ? e.message : t("Choose another skill file."),
      });
    }
  }
  return entries;
}

export function sameSkillRevision(base: Skill, latest?: Skill) {
  return (
    latest?.id === base.id &&
    latest.workspace_id === base.workspace_id &&
    latest.name === base.name &&
    latest.origin === base.origin &&
    latest.current?.id === base.current?.id &&
    latest.proposed?.id === base.proposed?.id &&
    latest.state === base.state
  );
}

export type PackTarget =
  { kind: "install" } | { kind: "update"; skill: VersionedSkill } | { kind: "collision" } | { kind: "stale" };

export function packTarget(name: string, plan: ImportPlan, reviewed?: Skill, current?: Skill): PackTarget {
  if (reviewed ? !sameSkillRevision(reviewed, current) : current) return { kind: "stale" };
  if (!reviewed) return { kind: "install" };
  // Renaming makes a new skill. Only a matching active file import may be revised here.
  if (
    name === plan.name &&
    reviewed.origin === fileSkillOrigin &&
    reviewed.state === "active" &&
    reviewed.current &&
    !reviewed.proposed
  )
    return { kind: "update", skill: { ...reviewed, current: reviewed.current } };
  return { kind: "collision" };
}

type SaveTarget = Extract<PackTarget, { kind: "install" | "update" }>;

export function packSaveInput(name: string, plan: ImportPlan, target: SaveTarget): SkillSave {
  const content = { skill_md: plan.instructions(name), files: plan.files };
  return target.kind === "update"
    ? { ...content, id: target.skill.id, expected_version: target.skill.current.version }
    : { ...content, create_only: true, origin: fileSkillOrigin };
}

export type PackWrite = { folder: string; name: string; input: SkillSave };
export type PackResult = PackWrite &
  (
    | { kind: "saved"; skill: VersionedSkill }
    | { kind: "failed"; error: ReturnType<typeof asError> }
    | { kind: "uncertain" }
    | { kind: "skipped" }
  );

export async function savePack(
  writes: PackWrite[],
  save: (input: SkillSave) => Promise<Skill>,
  canContinue: () => boolean,
): Promise<PackResult[]> {
  const results: PackResult[] = [];
  let stopped = false;
  for (const write of writes) {
    if (stopped || !canContinue()) {
      results.push({ ...write, kind: "skipped" });
      continue;
    }
    try {
      const skill = await save(write.input);
      if (
        skill.name !== write.name ||
        skill.state !== "active" ||
        !skill.current ||
        skill.proposed ||
        (write.input.id ? skill.id !== write.input.id : skill.origin !== fileSkillOrigin)
      ) {
        results.push({ ...write, kind: "uncertain" });
        stopped = true;
      } else {
        results.push({ ...write, kind: "saved", skill: { ...skill, current: skill.current } });
      }
    } catch (e) {
      const error = asError(e);
      if (["conflict", "invalid_input", "not_found", "denied", "auth_required"].includes(error.code)) {
        results.push({ ...write, kind: "failed", error });
        stopped = error.code === "denied" || error.code === "auth_required";
      } else {
        results.push({ ...write, kind: "uncertain" });
        stopped = true;
      }
    }
  }
  return results;
}
