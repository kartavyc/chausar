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

export type SkillFolder = { name: string; files: File[]; folder: string };
export const maxPackFiles = 512;
const packError = () =>
  new Error(t("Choose one skill folder or a pack with one folder per skill and no shared files."));

// Inspect names only. Reading the contents of a sibling before a choice could
// reveal a private document from a different folder.
export function skillFolders(input: FileList | File[]): SkillFolder[] {
  if (input.length > maxPackFiles)
    throw new Error(t("This pack has over 512 files. Choose a smaller folder."));
  const files = Array.from(input);
  const main = files.filter((f) => /\/skill\.md$/i.test(f.webkitRelativePath));
  if (!main.length || (main.length === 1 && main[0]!.webkitRelativePath.split("/").length === 2)) return [];
  const root = main[0]!.webkitRelativePath.split("/")[0]!;
  const paths = new Set<string>();
  const groups = new Map<string, SkillFolder>();
  for (const file of main) {
    const folder = file.webkitRelativePath.slice(0, -"/SKILL.md".length);
    if (!folder.startsWith(root + "/") || folder.length > 260 || folder.split("/").length > 8)
      throw packError();
    const parts = folder.split("/");
    if (parts.some((p) => !/^[\p{L}\p{N}_-][\p{L}\p{N}\p{M}_. -]*$/u.test(p) || /[. ]$/.test(p)))
      throw packError();
    const name = folder.slice(root.length + 1);
    check(name);
    const key = folder.normalize().toLowerCase();
    if (paths.has(key)) throw packError();
    paths.add(key);
    groups.set(folder, { name, folder, files: [] });
  }
  for (const file of files) {
    const path = file.webkitRelativePath;
    if (path.length > 320 || !path.startsWith(root + "/")) throw packError();
    const parts = path.split("/");
    const matches = parts.flatMap((part, i) => {
      if (i < 2 || !part) return [];
      const group = groups.get(parts.slice(0, i).join("/"));
      return group ? [group] : [];
    });
    // A pack may have a cover note or license. Anything else outside
    // a skill could be a required shared reference, so decline the pack.
    if (!matches.length && /^(?:readme\.md|licen[cs]e(?:\.txt|\.md)?)$/i.test(path.slice(root.length + 1)))
      continue;
    if (matches.length !== 1) throw packError();
    matches[0]!.files.push(file);
  }
  return Array.from(groups.values()).sort((a, b) => a.name.localeCompare(b.name));
}

export async function readSkill(
  input: File[],
  options: { folder?: string; keep?: SkillFile[] } = {},
): Promise<ImportPlan> {
  if (!input.length) throw malformed();
  if (input.length > 51) throw large();
  const root = options.folder ?? input[0]?.webkitRelativePath?.split("/")[0];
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
    const path = root ? relative.slice(root.length + 1) : relative;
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
  // A document-only correction leaves the installed references intact.
  if (!root && input.length === 1 && options.keep) {
    for (const file of options.keep) {
      check(file.path);
      check(file.text);
      files.push(file);
    }
  }
  if (files.length > 50) throw large();
  const paths = new Set(files.map((file) => file.path));
  verifyLinks(entry, paths);
  for (const file of files) {
    if (/\.md$/i.test(file.path)) {
      const parent = file.path.slice(0, file.path.lastIndexOf("/") + 1);
      verifyLinks(file.text, paths, parent);
    }
  }
  return plan(entry, files);
}

function verifyLinks(entry: string, paths: Set<string>, parent = "") {
  if (/(?:^|[\s('<"/\x60])(?:\.\.[/\\]|file:\/{1,3}|[a-z]:[/\\]|~\/)/iu.test(entry)) throw missing();
  const selected = (path: string) => paths.has(parent + path) || (!parent && /^skill\.md$/i.test(path));
  // Check inline links and reference definitions. A local path must resolve inside this skill.
  for (const match of entry.matchAll(
    /(?:\]\(\s*|^ {0,3}\[[^\]\n]+\]:[ \t]*)(?:<([^<>\n]+)>|([^\s<>)]+))/gmu,
  )) {
    const link = (match[1] ?? match[2] ?? "").split(/[?#]/)[0]!;
    let path: string;
    try {
      path = decodeURIComponent(link);
    } catch {
      throw malformed();
    }
    if (/^(?:file:|[a-z]:[/\\]|[/\\]|~\/)/i.test(path) || /\\|(?:^|\/)\.\.(?:\/|$)/.test(path))
      throw missing();
    if (!path || /^[a-z][a-z\d+.-]*:/i.test(path)) continue;
    path = path.replace(/^\.\//, "");
    if (!selected(path)) throw missing();
  }
  for (const match of entry.matchAll(
    /(?:^|[\s('"\x60])((?:(?:references|assets|examples|templates)\/|\.\/)[\p{L}\p{N}\p{M}_./-]+\.[a-z0-9]+)/giu,
  )) {
    if (match[1] && !selected(match[1].replace(/^\.\//, ""))) throw missing();
  }
}
