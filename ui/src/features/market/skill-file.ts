import type { SkillFile } from "@/contracts";
import { t } from "@/i18n";
import { checkText } from "../agents/exchange";
import { inspectImage, isSkillImage, readImage, storedImageSize } from "./skill-image";
import { followLinks, malformed, parentOf, relativePath, resolvePath } from "./skill-links";

export type ImportPlan = {
  name: string;
  instructions: (name: string) => string;
  files: SkillFile[];
  /** Files from outside the skill's folder: those copied into it, and those it does not link to. */
  shared?: { copied: string[]; unlinked: string[] };
};

export function skillImportGuidance() {
  return t(
    "Review YAML, HTML, SVG, templates, .snippet files and supported script sources as text. Each still PNG, WebP or baseline JPEG image can be up to 200 KB. Leave out private files and sign-in details.",
  );
}

const unsafe = () =>
  new Error(
    t(
      "Use plain text, small PNG images or small WebP images. Baseline JPEGs without metadata also work. Remove unsupported files, private files and sign-in details first.",
    ),
  );
const large = () =>
  new Error(
    t("Use one SKILL.md up to 200 KB and up to 50 supporting files totalling 1 MB after image encoding."),
  );
const clash = () =>
  new Error(t("This skill has a file with the same path as a shared file. Rename one of them first."));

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
    if (/^#!/m.test(name) || scriptReference.test(name)) return "";
    check(name);
    return skillName(name);
  } catch {
    return "";
  }
}

function check(text: string) {
  if (
    /[\p{Cc}\p{Cf}]/u.test(text.replace(/[\n\r\t]/g, "")) ||
    /(?:https?:\/\/[^/\s]{1,300}@|[?&](?:key|secret|access_token|api_key|signature|token)=|(?:password|api[_-]?key|secret|token|private[_-]?key|authorization)["']?\s*[:=]\s*\S)/im.test(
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

const scriptReference = /(?:^|[\s(/])scripts\//im;

// Only rewrite the name line. The engine remains responsible for parsing the
// complete Markdown, including metadata and folded descriptions.
function plan(text: string, files: SkillFile[], shared?: ImportPlan["shared"]): ImportPlan {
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
    shared,
    instructions: (name) => {
      if (!name || name !== skillName(name)) throw malformed();
      const header = lines.map((line, i) => (i === index ? "name: " + name : line)).join("\n");
      return "---\n" + header + content.slice(end);
    },
  };
}

export const plainSkillPath = (path: string) =>
  path.split("/").every((p) => /^[\p{L}\p{N}_-][\p{L}\p{N}\p{M}_. -]*$/u.test(p) && !/[. ]$/.test(p));
const scriptFolder = /(?:^|\/)scripts(?:\/|$)/i;
export const isSkillScript = (path: string) => /^scripts\/.+\.(?:sh|bash|py|js|mjs|ts)$/i.test(path);
const scriptLimit = 64_000;
const scriptError = () =>
  new Error(t("Choose UTF-8 script source files up to 64 KB each from this skill’s scripts folder."));
function checkPath(path: string) {
  check(path);
  if (
    /(?:^|[/_. -])(?:credentials?|cookies?|secrets?|passwords?|tokens?|private[_-]?key)(?:[/_. -]|$)/i.test(
      path,
    )
  )
    throw unsafe();
}
// Markup and templates use the same text-only storage as Markdown and checklists.
const resourceFile =
  /\.(?:md|txt|csv|tsv|json|jsonl|jsonc|snippet|tmpl|ya?ml|toml|xml|html?|css|svg|mustache|hbs|liquid|j2|jinja2?)$/i;
const supported = (path: string) => resourceFile.test(path) || isSkillImage(path);
export type SkillImportFile = Pick<File, "name" | "size" | "type" | "webkitRelativePath" | "arrayBuffer">;

function storedSize(path: string, file: SkillImportFile) {
  // Only the picker supplies bytes. Never open a path from a document or an alias.
  if (
    file.name !== path.split("/").at(-1) ||
    /symlink|alias|shortcut|executable/i.test(file.type) ||
    (!isSkillScript(path) && /shellscript|javascript|ecmascript|x-python/i.test(file.type))
  )
    throw unsafe();
  if (isSkillScript(path) && file.size > scriptLimit) throw scriptError();
  return isSkillImage(path) ? storedImageSize(path, file.size) : file.size;
}
const packNote = /^(?:readme\.md|licen[cs]e(?:\.txt|\.md)?)$/i;
const pathKey = (path: string) => path.normalize().toLowerCase();

/** `shared` holds files outside every skill folder, by their path in the pack. */
export type SkillFolder = {
  name: string;
  files: SkillImportFile[];
  folder: string;
  shared?: ReadonlyMap<string, SkillImportFile>;
  allowScripts?: boolean;
};
export const maxPackFiles = 512;
const packError = () =>
  new Error(
    t(
      "Choose one skill folder or a pack with one folder per skill. Shared files can be supported text files, PNGs, WebPs or baseline JPEGs.",
    ),
  );

// Inspect names only. Reading the contents of a sibling before a choice could
// reveal a private document from a different folder.
export function skillFolders(input: ArrayLike<SkillImportFile>): SkillFolder[] {
  if (input.length > maxPackFiles)
    throw new Error(t("This pack has over 512 files. Choose a smaller folder."));
  const files = Array.from(input);
  const main = files.filter((f) => /\/skill\.md$/i.test(f.webkitRelativePath));
  if (!main.length || (main.length === 1 && main[0]!.webkitRelativePath.split("/").length === 2)) return [];
  const root = main[0]!.webkitRelativePath.split("/")[0]!;
  const paths = new Set<string>();
  const groups = new Map<string, SkillFolder>();
  const shared = new Map<string, SkillImportFile>();
  for (const file of main) {
    const folder = file.webkitRelativePath.slice(0, -"/SKILL.md".length);
    if (!folder.startsWith(root + "/") || folder.length > 260 || folder.split("/").length > 8)
      throw packError();
    // A reserved folder is rejected by readSkill before reading its files.
    // Keep unrelated siblings available for individual review.
    if (!plainSkillPath(folder)) throw packError();
    const name = folder.slice(root.length + 1);
    check(name);
    const key = pathKey(folder);
    if (paths.has(key)) throw packError();
    paths.add(key);
    groups.set(folder, { name, folder, files: [], shared, allowScripts: true });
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
    // Hold a file outside every skill without reading it. It is only read
    // for a skill that links to it. Check the file type before offering the pack.
    if (!matches.length) {
      const name = path.slice(root.length + 1);
      if (packNote.test(name) && !resourceFile.test(name)) continue;
      if (
        parts.length > 10 ||
        !plainSkillPath(name) ||
        scriptFolder.test(name) ||
        !supported(name) ||
        paths.has(pathKey(path))
      )
        throw packError();
      checkPath(name);
      paths.add(pathKey(path));
      shared.set(name, file);
      continue;
    }
    if (matches.length !== 1) throw packError();
    matches[0]!.files.push(file);
  }
  return Array.from(groups.values()).sort((a, b) => a.name.localeCompare(b.name));
}

async function readText(path: string, file: SkillImportFile, allowScripts: boolean) {
  let text;
  try {
    const bytes = await file.arrayBuffer();
    if (bytes.byteLength !== file.size) throw unsafe();
    text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch {
    throw unsafe();
  }
  checkResourceText(path, text, allowScripts);
  return text;
}
function checkResourceText(path: string, text: string, allowScripts: boolean) {
  // Keep a UTF-8 BOM in the saved resource, while scanning all the source that follows it.
  const source = text.replace(/^\uFEFF/u, "");
  check(source);
  if (isSkillScript(path)) {
    if (new Blob([text]).size > scriptLimit) throw scriptError();
  } else if (
    /^#!/m.test(source) ||
    ((!allowScripts || !/\.md$/i.test(path)) && scriptReference.test(source))
  ) {
    throw unsafe();
  }
}
function readResource(path: string, file: SkillImportFile, allowScripts = false) {
  return isSkillImage(path) ? readImage(file) : readText(path, file, allowScripts);
}
// Skills in a pack often link to the same file. Read and hold its contents once.
const sharedContent = new WeakMap<SkillImportFile, Promise<string>>();
function readShared(path: string, file: SkillImportFile) {
  const text = sharedContent.get(file) ?? readResource(path, file);
  sharedContent.set(file, text);
  return text;
}

export async function readSkill(
  input: SkillImportFile[],
  options: Partial<Omit<SkillFolder, "files">> & { keep?: SkillFile[] } = {},
): Promise<ImportPlan> {
  if (!input.length) throw malformed();
  if (input.length > 51) throw large();
  const root = options.folder ?? input[0]?.webkitRelativePath?.split("/")[0];
  const allowScripts = options.allowScripts ?? false;
  if (root && scriptFolder.test(root)) throw unsafe();
  const seen = new Set<string>();
  let total = 0;
  function claimPath(path: string) {
    checkPath(path);
    const key = pathKey(path);
    const allowed = scriptFolder.test(path) ? allowScripts && isSkillScript(path) : supported(path);
    if (!allowed || /\/skill\.md$/i.test(path) || seen.has(key)) throw unsafe();
    seen.add(key);
  }
  const selected = input.map((file) => {
    const relative = file.webkitRelativePath || file.name;
    if (relative.length > 320 || (root ? !relative.startsWith(root + "/") : !!file.webkitRelativePath))
      throw unsafe();
    if (relative.split("/").length > 10 || !plainSkillPath(relative)) throw unsafe();
    const path = root ? relative.slice(root.length + 1) : relative;
    claimPath(path);
    const main = /^skill\.md$/i.test(path);
    const size = storedSize(path, file);
    if (main ? size > 200000 : (total += size) > 1000000) throw large();
    return { file, path, main };
  });
  if (!seen.has("skill.md")) throw malformed();
  const files: SkillFile[] = [];
  let entry = "";
  for (const { file, path, main } of selected) {
    const text = await readResource(path, file, allowScripts);
    if (main) entry = text;
    else files.push({ path, text });
  }
  // A document-only correction leaves the installed references intact.
  if (!root && input.length === 1 && options.keep) {
    if (options.keep.length > 50) throw large();
    for (const file of options.keep) {
      const { path, text } = file;
      if (path.length > 320 || path.split("/").length > 10 || !plainSkillPath(path)) throw unsafe();
      claimPath(path);
      if ((total += new Blob([text]).size) > 1000000) throw large();
      if (isSkillImage(path)) await inspectImage(path, text);
      else checkResourceText(path, text, allowScripts);
      files.push(file);
    }
  }

  const own = new Set(files.map((file) => file.path));
  const { name = "", shared = new Map<string, File>() } = options;
  const copied = new Set<string>();
  // A shared file is copied into the skill at its path in the pack, so shared files still find
  // each other. Only links from the skill's own files need to point to the copy.
  const link = (at: string, text: string) =>
    followLinks(text, parentOf(at), (path) => {
      const local = resolvePath(parentOf(at), path);
      if (local !== undefined && (own.has(local) || /^skill\.md$/i.test(local))) return path;
      const target = resolvePath(name + "/" + parentOf(at), path);
      if (target === undefined || scriptFolder.test(target) || !shared.has(target)) return undefined;
      if (seen.has(pathKey(target))) throw clash();
      copied.add(target);
      return relativePath(parentOf(at), target);
    });
  const instructions = link("SKILL.md", entry);
  const linked = files.map((file) =>
    /\.md$/i.test(file.path) ? { ...file, text: link(file.path, file.text) } : file,
  );
  // Files found on the way join the end of the set and are visited too.
  for (const path of copied) {
    const file = shared.get(path)!;
    if (files.length + copied.size > 50 || (total += storedSize(path, file)) > 1000000) throw large();
    let text = await readShared(path, file);
    if (/\.md$/i.test(path))
      text = followLinks(text, parentOf(path), (to) => {
        const target = resolvePath(parentOf(path), to);
        if (target === undefined || scriptFolder.test(target) || !shared.has(target)) return undefined;
        if (seen.has(pathKey(target))) throw clash();
        copied.add(target);
        return to;
      });
    linked.push({ path, text });
  }
  // Rewritten links can also grow when a path needs escaping.
  if (new Blob(linked.map((file) => file.text)).size > 1000000) throw large();
  const unlinked = Array.from(shared.keys()).filter((path) => !copied.has(path) && !packNote.test(path));
  return plan(
    instructions,
    linked,
    copied.size || unlinked.length ? { copied: Array.from(copied), unlinked } : undefined,
  );
}
