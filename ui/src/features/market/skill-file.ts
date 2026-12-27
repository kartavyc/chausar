import type { SkillFile } from "@/contracts";
import { t } from "@/i18n";
import { checkText } from "../agents/exchange";

export type ImportPlan = {
  name: string;
  instructions: (name: string) => string;
  files: SkillFile[];
};

const malformed = () =>
  new Error(
    t("Choose a SKILL.md with a name and description between two --- lines, followed by the instructions."),
  );
const unsafe = () =>
  new Error(t("Use plain text only. Remove scripts, private files and sign-in details first."));
const large = () =>
  new Error(t("Use one SKILL.md up to 200 KB and up to 50 supporting files totalling 1 MB."));
const missing = () =>
  new Error(t("A reference is missing. Choose the whole skill folder with its supporting files."));

export function skillName(name: string) {
  return [
    ...name
      .trim()
      .toLowerCase()
      .replace(/[^\p{L}\p{N}]+/gu, "-")
      .replace(/^-|-$/gu, ""),
  ]
    .slice(0, 64)
    .join("")
    .replace(/-$/, "");
}

export function safeName(name: string) {
  try {
    check(name);
    return skillName(name);
  } catch {
    return "";
  }
}

function check(text: string) {
  if (
    /[\p{Cc}\p{Cf}]/u.test(text.replace(/[\n\r\t]/g, "")) ||
    /(?:https?:\/\/[^/\s]{1,300}@|[?&](?:key|secret|access_token|api_key|signature|token)=|(?:password|api[_-]?key|secret|token|private[_-]?key|authorization)["']?\s*[:=]\s*\S|^#!|(?:^|[\s(/])scripts\/)/im.test(
      text,
    )
  )
    throw unsafe();
  try {
    checkText(text);
  } catch {
    throw unsafe();
  }
}

// Only rewrite the name line. The engine remains responsible for parsing the
// complete Markdown, including metadata and folded descriptions.
function plan(text: string, files: SkillFile[]): ImportPlan {
  const content = text.replace(/\r\n/g, "\n").trimStart();
  const end = content.indexOf("\n---", 4);
  if (
    !content.startsWith("---\n") ||
    end < 5 ||
    end > 16384 ||
    content[end + 4] !== "\n" ||
    !content.slice(end + 5).trim()
  )
    throw malformed();
  const lines = content.slice(4, end).split("\n");
  let index = -1;
  let description = false;
  lines.forEach((line, i) => {
    if (!line.trim() || line.startsWith(" ") || line.startsWith("#") || line.startsWith("- ")) return;
    const pair = /^([a-zA-Z0-9_.-]+) *:(.*)$/.exec(line);
    if (!pair) throw malformed();
    if (pair[1] === "name") {
      if (index !== -1) throw malformed();
      index = i;
    }
    if (pair[1] === "description") {
      if (description || !pair[2]?.trim()) throw malformed();
      description = true;
    }
  });
  const original = lines[index]?.split(":").slice(1).join(":").trim().split(" #")[0];
  if (
    !description ||
    !original ||
    [">", "|", "["].some((prefix) => original.startsWith(prefix)) ||
    lines
      .slice(index + 1)
      .find((s) => s.trim())
      ?.startsWith(" ")
  )
    throw malformed();
  return {
    name: skillName(original),
    files,
    instructions: (name) => {
      if (!name || name !== skillName(name)) throw malformed();
      const header = lines.map((line, i) => (i === index ? "name: " + name : line)).join("\n");
      return "---\n" + header + content.slice(end);
    },
  };
}

export async function readSkill(input: File[]): Promise<ImportPlan> {
  if (!input.length) throw malformed();
  if (input.length > 51) throw large();
  const root = input[0]?.webkitRelativePath?.split("/")[0];
  const seen = new Set<string>();
  let total = 0;
  const selected = input.map((file) => {
    const relative = file.webkitRelativePath || file.name;
    if (relative.length > 320 || (root ? !relative.startsWith(root + "/") : !!file.webkitRelativePath))
      throw unsafe();
    const parts = relative.split("/");
    if (
      parts.length > 10 ||
      parts.some(
        (p) => !/^[\p{L}\p{N}_-][\p{L}\p{N}\p{M}_. -]*$/u.test(p) || /[. ]$/.test(p) || /^scripts$/i.test(p),
      )
    )
      throw unsafe();
    const path = root ? parts.slice(1).join("/") : relative;
    check(path);
    if (
      /(?:^|[/_. -])(?:credentials?|cookies?|secrets?|passwords?|tokens?|private[_-]?key)(?:[_. -]|$)/i.test(
        path,
      )
    )
      throw unsafe();
    if (seen.has(path.normalize().toLowerCase())) throw unsafe();
    seen.add(path.normalize().toLowerCase());
    const main = /^skill\.md$/i.test(path);
    if (!main && (!/\.(?:md|txt|csv|json)$/i.test(path) || /\/skill\.md$/i.test(path))) throw unsafe();
    if (main ? file.size > 200000 : (total += file.size) > 1000000) throw large();
    return { file, path, main };
  });
  if (!seen.has("skill.md")) throw malformed();
  const files: SkillFile[] = [];
  let entry = "";
  for (const { file, path, main } of selected) {
    let text;
    try {
      text = new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer());
    } catch {
      throw unsafe();
    }
    check(text);
    if (main) entry = text;
    else files.push({ path, text });
  }
  const paths = new Set(files.map((file) => file.path));
  // Only check local document links. Never load a URL to complete a skill.
  for (const match of entry.matchAll(/\]\(<?([^\s<>)?#]{1,1024})/gu)) {
    const link = match[1];
    if (!link || /^[a-z][a-z\d+.-]*:|^\/\//i.test(link)) continue;
    let path;
    try {
      path = decodeURIComponent(link).replace(/^\.\//, "");
    } catch {
      throw malformed();
    }
    if (/\.[a-z0-9]+$/i.test(path) && !/^skill\.md$/i.test(path) && !paths.has(path)) throw missing();
  }
  for (const match of entry.matchAll(
    /(?:^|[\s('"\x60])(?:\.\/)?((?:references|assets|examples|templates)\/[\p{L}\p{N}\p{M}_./-]+\.[a-z0-9]+)/giu,
  )) {
    if (match[1] && !paths.has(match[1])) throw missing();
  }
  return plan(entry, files);
}
