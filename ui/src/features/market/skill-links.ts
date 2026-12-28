import { t } from "@/i18n";

export const malformed = () =>
  new Error(
    t("Choose a SKILL.md with a name and description between two --- lines, followed by the instructions."),
  );
export const missing = () =>
  new Error(t("A reference is missing. Choose the whole skill folder with its supporting files."));
const outside = () =>
  new Error(
    t(
      "A reference points to a file outside this skill. Choose the whole pack and keep that file outside the other skill folders.",
    ),
  );

export const parentOf = (path: string) => path.slice(0, path.lastIndexOf("/") + 1);

/** Resolve a relative path against a folder. Undefined when it leaves the top or is not a plain path. */
export function resolvePath(folder: string, path: string): string | undefined {
  const parts = folder.split("/").filter(Boolean);
  for (const part of path.split("/")) {
    if (!part) return undefined;
    if (part === ".") continue;
    if (part !== "..") parts.push(part);
    else if (!parts.pop()) return undefined;
  }
  return parts.join("/");
}

export function relativePath(folder: string, target: string) {
  const from = folder.split("/").filter(Boolean);
  const to = target.split("/");
  while (from.length && to.length > 1 && from[0] === to[0]) {
    from.shift();
    to.shift();
  }
  return "../".repeat(from.length) + to.join("/");
}

// Inline links and reference definitions, then paths written as ordinary text. The character before
// a path is captured because older system web views cannot look behind a match.
const reference =
  /(\]\(\s*|^ {0,3}\[[^\]\n]+\]:[ \t]*)(?:<([^<>\n]+)>|([^\s<>)]+))|(^|[\s('"\x60])((?:(?:references|assets|examples|templates|scripts|\{baseDir\})\/|\.\/)[\p{L}\p{N}\p{M}_./-]+\.[a-z0-9]+)|(^|[^\p{L}\p{N}\p{M}_./\\-])(\.\.\/[\p{L}\p{N}\p{M}_./-]+\.[a-z0-9]+)/gimu;
const parentPath = /(?:^|[^\p{L}\p{N}\p{M}_.-])\.\.[/\\]/u;
const devicePath = /(?:^|[\s('<"/\x60])(?:file:\/{1,3}|[a-z]:[/\\]|~\/)/iu;

/**
 * Check every local reference in a document. `find` answers with the path to write instead, the same
 * path to leave the text alone, or undefined when the file was not chosen.
 */
export function followLinks(
  text: string,
  folder: string,
  find: (path: string) => string | undefined,
): string {
  const bom = text.startsWith("\uFEFF") ? "\uFEFF" : "";
  const source = text.slice(bom.length);
  const follow = (whole: string) => {
    const link = whole.split(/[?#]/)[0]!;
    let path: string;
    try {
      path = decodeURIComponent(link);
    } catch {
      throw malformed();
    }
    if (/^(?:file:|[a-z]:[/\\]|[/\\]|~\/)/i.test(path) || path.includes("\\")) throw missing();
    if (!path) return whole;
    if (/^[a-z][a-z\d+.-]*:/i.test(path)) {
      if (/\/scripts\//i.test(path)) throw missing();
      return whole;
    }
    // A portable skill may name its own root. Store ordinary relative links,
    // never a device path or an instruction to expand a variable at runtime.
    let target = path;
    if (path.startsWith("{baseDir}/")) {
      const rootPath = resolvePath("", path.slice("{baseDir}/".length));
      if (!rootPath) throw outside();
      target = relativePath(folder, rootPath);
    }
    const next = find(target);
    if (next === undefined) throw /(?:^|\/)\.\.(?:\/|$)/.test(path) ? outside() : missing();
    return next === path ? whole : next + whole.slice(link.length);
  };
  const result = source.replace(
    reference,
    (
      _,
      lead?: string,
      angled?: string,
      plain?: string,
      before?: string,
      nearby?: string,
      edge?: string,
      parent?: string,
    ) => {
      if (nearby !== undefined) return before + follow(nearby);
      if (parent !== undefined) return edge + follow(parent);
      if (angled !== undefined) return lead + "<" + follow(angled) + ">";
      // A space would end a link that has no angle brackets.
      return lead + follow(plain!).replaceAll(" ", "%20");
    },
  );
  // Anything left that leaves the folder, such as a whole directory, could not be checked.
  const rest = source.replace(reference, " ");
  if (devicePath.test(rest)) throw missing();
  if (/(?:^|[\s('/"`])scripts\//imu.test(rest)) throw missing();
  if (parentPath.test(rest)) throw outside();
  return bom + result;
}
