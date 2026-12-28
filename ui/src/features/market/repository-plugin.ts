import type { McpAdd, McpServer, Skill, SkillSave } from "@/contracts";
import { readPack, savePack, type PackEntry, type PackWrite } from "./skill-pack";
import { safeName, type SkillFolder } from "./skill-file";
import {
  groupRepositoryTools,
  repositoryTools,
  saveRepositoryTools,
  type RepositoryTool,
} from "./repository-tools";

export type RepositorySource = { repository: string; revision: string; folder: string };
export type RepositorySnapshot = RepositorySource & {
  files: { path: string; base64: string }[];
  omitted: number;
};
export type RepositoryReview = RepositorySource & {
  skills: PackEntry[];
  tools: RepositoryTool[];
  omitted: number;
};

export const repositoryPreviewOp = "market.repository_preview";

export async function installRepositorySelection(
  selection: { skills: PackWrite[]; tools: RepositoryTool[] },
  workspace: string,
  save: (input: SkillSave) => Promise<Skill>,
  add: (input: McpAdd) => Promise<McpServer>,
  canContinue: () => boolean,
) {
  const skills = await savePack(
    selection.skills,
    async (input) => {
      const skill = await save(input);
      if (skill.workspace_id !== workspace) throw new Error("Skill result was outside its workspace");
      return skill;
    },
    canContinue,
  );
  const stopped = skills.some(
    (result) =>
      result.kind === "uncertain" ||
      result.kind === "skipped" ||
      (result.kind === "failed" && ["auth_required", "denied"].includes(result.error.code)),
  );
  const tools = await saveRepositoryTools(selection.tools, workspace, add, () => !stopped && canContinue());
  return { skills, tools };
}

export async function reviewRepository(snapshot: RepositorySnapshot): Promise<RepositoryReview> {
  const { files, ...source } = snapshot;
  const folders = new Map<string, SkillFolder>();
  const rejected = new Set<string>();
  const tools: (RepositoryTool | undefined)[] = [];
  let omitted = source.omitted;
  for (const { path } of files) {
    const parts = path.split("/");
    if (parts.pop() !== "SKILL.md") continue;
    const name = parts.join("/");
    if (name && !safeName(name)) {
      rejected.add(name);
      omitted++;
      continue;
    }
    folders.set(name, {
      name: name || ".",
      folder: ["repository", name].filter(Boolean).join("/"),
      files: [],
    });
  }
  for (const { path, base64 } of files) {
    if (/^(?:mcp\.json|\.mcp\.json|plugin\.json|\.[a-z]+-plugin\/plugin\.json)$/.test(path)) {
      try {
        const text = new TextDecoder("utf-8", { fatal: true }).decode(bytes(base64));
        tools.push(...repositoryTools(text, path));
      } catch {
        tools.push(undefined);
      }
      continue;
    }
    const parts = path.split("/");
    const name = parts.pop()!;
    while (parts.length && !folders.has(parts.join("/")) && !rejected.has(parts.join("/"))) parts.pop();
    const folder = parts.join("/");
    if (rejected.has(folder)) continue;
    const shelf = folders.get(folder);
    if (!shelf) continue;
    try {
      const file = new File([bytes(base64)], name);
      Object.defineProperty(file, "webkitRelativePath", { value: `repository/${path}` });
      shelf.files.push(file);
    } catch {
      // A skill with an unreadable resource must not look like a complete skill.
      rejected.add(folder);
      folders.delete(folder);
      omitted++;
    }
  }
  const grouped = groupRepositoryTools(tools);
  return {
    ...source,
    skills: await readPack(Array.from(folders.values()).sort((a, b) => a.name.localeCompare(b.name))),
    tools: grouped.plans,
    omitted: omitted + grouped.omitted,
  };
}

function bytes(base64: string) {
  return Uint8Array.from(atob(base64), (character) => character.charCodeAt(0));
}
