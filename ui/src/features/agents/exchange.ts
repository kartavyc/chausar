import type { AgentBundle } from "@/contracts";
import { t } from "@/i18n";

export const maxSize = 2 * 1024 * 1024;
export const invalidAgentFile = () =>
  new Error(t("Choose an exported Chausar agent file, a bot setup export or a plain text profile."));
const obj = (v: unknown) => v !== null && typeof v === "object" && !Array.isArray(v);
const strings = (v: unknown) =>
  v === undefined || (Array.isArray(v) && v.every((x) => typeof x === "string"));

// The export deliberately omits sign-ins. A profile or an included script can still
// contain a pasted credential. Keep these checks local and never echo a match.
export function checkText(text: string) {
  if (!text.trim()) throw invalidAgentFile();
  if (new Blob([text]).size > maxSize) throw new Error(t("Choose a file smaller than 2 MB."));
  checkDecoded(text);
}

function checkDecoded(text: string) {
  if (text.includes("\u0000")) throw invalidAgentFile();
  if (
    /-----BEGIN (?:[A-Z]+ )?PRIVATE KEY-----|(?:\bBearer\s+|(?:password|access[_-]?token|api[_-]?key|client[_-]?secret)[\s"']*[:=][\s"']*)[A-Za-z0-9_.+/=-]{10,}|(?:sk-(?:proj-)?|ghp_|xox[baprs]-)[A-Za-z0-9_-]{20,}/i.test(
      text,
    )
  )
    throw new Error(
      t("This looks like it contains a sign-in secret. Remove it from the original and try again."),
    );
}

export function privateProfileText(value: string) {
  return (
    /[\p{Cc}\u061c\u200b\u200e\u200f\u202a-\u202e\u2060-\u2069\ufeff]/u.test(
      value.replace(/[\n\r\t]/g, ""),
    ) ||
    /\S@\S|(?:\p{Nd}[ ().-]*){9}\p{Nd}|[/\\](?:Users|home)[/\\]|[?&](?:key|signature|code|auth|sig)=/iu.test(
      value,
    ) ||
    /\b(?:sk-|gh[pousr]_|github_pat_|xox[baprs]-|AIza|AKIA|ASIA|ya29\.)[\w-]{10,}|\bBasic\s+[a-z0-9+/]{16,}|\bBearer\s+[\w.+/-]{8,}/i.test(
      value,
    ) ||
    /(?:token|secret|password|passwd|pwd|passcode|api[ _-]?key|authorization|cookie|private[ _-]?key)["']?\s*(?:[:=]|\sis\s)\s*\S/i.test(
      value,
    )
  );
}

function native(source: string): AgentBundle {
  let parsed: unknown;
  try {
    parsed = JSON.parse(source);
  } catch {
    throw invalidAgentFile();
  }
  if (!obj(parsed)) throw invalidAgentFile();
  const bundle = parsed as AgentBundle;
  if (
    !["chausar.agents/1", "chausar.agents/2", "chausar.agents/3"].includes(bundle.format) ||
    !Array.isArray(bundle.agents) ||
    bundle.agents.length === 0 ||
    bundle.agents.length > 100 ||
    (bundle.skills !== undefined && !Array.isArray(bundle.skills))
  )
    throw invalidAgentFile();
  const names = new Set<string>();
  for (const skill of bundle.skills ?? []) {
    if (
      !obj(skill) ||
      typeof skill.name !== "string" ||
      !skill.name.trim() ||
      names.has(skill.name) ||
      skill.name === "@none" ||
      typeof skill.description !== "string" ||
      typeof skill.body !== "string" ||
      (skill.files !== undefined &&
        (!Array.isArray(skill.files) ||
          skill.files.some((f) => !obj(f) || typeof f.path !== "string" || typeof f.text !== "string")))
    )
      throw invalidAgentFile();
    names.add(skill.name);
  }
  for (const row of bundle.agents) {
    if (!obj(row) || !obj(row.agent) || !strings(row.skills)) throw invalidAgentFile();
    const a = row.agent;
    const refs = row.skills ?? [];
    if (
      (a.wait_for_ai !== undefined && typeof a.wait_for_ai !== "boolean") ||
      (a.wait_for_ai === true && bundle.format !== "chausar.agents/3") ||
      typeof a.name !== "string" ||
      !a.name.trim() ||
      !strings(a.tools) ||
      !strings(a.skills) ||
      a.skills?.length ||
      [a.instructions, a.role, a.description, a.personality, a.provider_id, a.model].some(
        (v) => v != null && typeof v !== "string",
      ) ||
      (a.fallbacks !== undefined &&
        (!Array.isArray(a.fallbacks) ||
          a.fallbacks.some(
            (f) => !obj(f) || [f.model, f.provider_id].some((v) => v != null && typeof v !== "string"),
          ))) ||
      (refs.some((k) => !names.has(k)) &&
        !(refs.length === 1 && refs[0] === "@none" && bundle.format !== "chausar.agents/1"))
    )
      throw invalidAgentFile();
  }
  // Check decoded values too. An escaped control character or an escaped
  // fragment of a credential is invisible to the raw file check.
  JSON.stringify(bundle, (_key, value) => {
    if (typeof value === "string") checkDecoded(value);
    return value;
  });
  return bundle;
}

export function readAgentFile(name: string, raw: string): AgentBundle {
  const source = raw.replace(/^\uFEFF/, "").trim();
  checkText(source);
  if (/\.json$/i.test(name)) return native(source);
  if (!/\.(?:md|txt)$/i.test(name)) throw invalidAgentFile();
  // Recognise a short, plain profile name only. No YAML parser, command loading,
  // permissions, environment, model, remote instructions or Markdown renderer.
  const header = source.match(/^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/);
  const instructions = source.slice(header?.[0].length ?? 0).trim();
  if (!instructions) throw invalidAgentFile();
  const title =
    header?.[1]?.match(/^name:[ \t]*([\p{L}\p{M}\p{N} _-]{1,70})[ \t]*$/mu)?.[1]?.trim() ||
    instructions.match(/^#\s+([^\n\r]{1,70})/m)?.[1]?.trim() ||
    name.replace(/\.\w+$/, "");
  return {
    format: "chausar.agents/2",
    skills: [],
    agents: [
      {
        agent: {
          name: title,
          instructions,
          autonomy: "suggest",
          plan_first: true,
          tools: ["view.show"],
          skills: [],
          network: false,
        },
        skills: ["@none"],
      },
    ],
  };
}

export function transferCopy(bundle: AgentBundle, full: boolean): AgentBundle {
  if (full) return bundle;
  return {
    format: bundle.agents.some(({ agent }) => agent.wait_for_ai) ? "chausar.agents/3" : "chausar.agents/2",
    skills: [],
    agents: bundle.agents.map(({ agent }) => ({
      agent: {
        name: agent.name,
        role: agent.role,
        description: agent.description,
        instructions: agent.instructions,
        personality: agent.personality,
        wait_for_ai: agent.wait_for_ai,
        tools: ["view.show"],
        skills: [],
        autonomy: "suggest",
        network: false,
        plan_first: true,
      },
      skills: ["@none"],
    })),
  };
}
