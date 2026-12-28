import type { AgentBundle } from "@/contracts";
import { t } from "@/i18n";
import { checkText, privateProfileText, transferCopy } from "./exchange";

const manifestName = "openbot-import.json";
const invalid = () =>
  new Error(t("Check the OpenBot export. Choose a version 1 ZIP with matching agent folders."));

function safePath(path: string) {
  return (
    path.length <= 1024 &&
    !/[\\:\p{Cc}\u202a-\u202e\u2066-\u2069]/u.test(path) &&
    path
      .split("/")
      .every(
        (part) =>
          part &&
          !/^(?:\.{1,2}|\.git|node_modules)$/i.test(part) &&
          !/^\.env|private.*key|\.(?:zip|tar|tgz|gz|rar|7z)$/i.test(part),
      )
  );
}

// Accept the root manifest or one surrounding folder. Never look for exports
// inside a workspace or allow two formats to compete for the same review.
export function openBotLayout(names: string[]) {
  const manifest = names.find((name) => /^(?:[^/]+\/)?openbot-import\.json$/i.test(name));
  if (!manifest) return;
  const prefix = manifest.slice(0, -manifestName.length);
  const paths = new Set<string>();
  if (!manifest.endsWith(manifestName)) throw invalid();
  for (const name of names) {
    if (!name.startsWith(prefix) || !safePath(name.replace(/\/$/, ""))) throw invalid();
    if (name === prefix || name === manifest) continue;
    const path = name.slice(prefix.length);
    if (!path.startsWith("agents/")) throw invalid();
    paths.add(path);
  }
  return { manifest, paths };
}

function record(value: unknown): value is Record<string, unknown> {
  return !!value && typeof value === "object" && !Array.isArray(value);
}

// Only text that the owner can see and edit may cross the workspace boundary.
// Recheck the actual edits before submitting, without quoting any match.
export function checkOpenBotProfile(agent: AgentBundle["agents"][number]["agent"]) {
  for (const text of [agent.name, agent.role, agent.instructions]) {
    if (!text?.trim()) continue;
    checkText(text);
    if (
      privateProfileText(text) ||
      text.includes("://") ||
      /\p{Cs}/u.test(text) ||
      /\bbearer\s+\S|(?:पासवर्ड|गुप्त कुंजी|टोकन)\s*[:=]/iu.test(text)
    )
      throw new Error(
        t("Remove private details, links and hidden characters from the profile and try again."),
      );
  }
}

export function openBotProfiles(data: unknown, paths: ReadonlySet<string>): AgentBundle {
  if (
    !record(data) ||
    data.format !== "openbot-agent-import" ||
    data.version !== 1 ||
    !Array.isArray(data.agents) ||
    !data.agents.length
  )
    throw invalid();
  if (data.agents.length > 100) throw new Error(t("Choose a ZIP with up to 100 agents."));

  const keys = new Set<string>();
  const agents = data.agents.map((row: unknown) => {
    if (!record(row)) throw invalid();
    const { key, name, description, title, avatar, files, skills = [] } = row;
    if (
      typeof key !== "string" ||
      !/^[a-z0-9](?:[a-z0-9-]{0,62}[a-z0-9])?$/.test(key) ||
      keys.has(key) ||
      typeof name !== "string" ||
      !name.trim() ||
      name.trim().length > 80 ||
      /\p{Cc}/u.test(name) ||
      (title != null && (typeof title !== "string" || title.length > 120 || /\p{Cc}/u.test(title))) ||
      typeof description !== "string" ||
      description.length > 2000 ||
      !Array.isArray(skills) ||
      skills.length > 256
    )
      throw invalid();
    keys.add(key);
    const prefix = `agents/${key}/`;
    const reference = (value: unknown, skill = false) => {
      if (typeof value !== "string" || value.length > 1024) throw invalid();
      let path = value.replaceAll("\\", "/").replace(/\/$/, "");
      if (skill && !path.includes("/")) path = prefix + "skills/" + path;
      if (!path.startsWith(prefix) || !safePath(path)) throw invalid();
      return path;
    };
    if (avatar != null && !paths.has(reference(avatar))) throw invalid();
    if (files != null) {
      const folder = reference(files) + "/";
      if (![...paths].some((path) => path.startsWith(folder))) throw invalid();
    }
    for (const skill of skills) {
      if (!paths.has(reference(skill, true) + "/SKILL.md")) throw invalid();
    }
    // The v1 format calls its standing instructions "description". Never
    // follow references to longer instructions or read any attachment.
    const agent = { name: name.trim(), role: title?.trim(), instructions: description.trim() };
    checkOpenBotProfile(agent);
    return { agent };
  });
  for (const path of paths) {
    if (path === "agents/") continue;
    const [, key, entry] = path.split("/", 3);
    if (!key || !keys.has(key) || entry === undefined) throw invalid();
  }
  return transferCopy({ format: "chausar.agents/2", agents }, false);
}
