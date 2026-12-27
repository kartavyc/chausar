// Vite and the release check use the same inventory. The production lockfile
// also covers hoisted peers and local font assets that JS chunk analysis misses.
import { existsSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

const bad = /(^|[^L])GPL|AGPL|LGPL|SSPL|BUSL|Commons Clause|Elastic|PolyForm/i;
const licenceFile = /^(?:licen[sc]e|copying|ofl)(?:\.(?:md|txt))?$/i;
const noticeFile =
  /^(?:copyright(?:notice)?|(?:third[-_]?party[-_]?)?notices?)(?:\.(?:md|txt))?$/i;
const read = (path) =>
  readFileSync(path, "utf8").replace(/\r\n?/g, "\n").trim();

export function uiNotices(
  root = fileURLToPath(new URL("../ui/", import.meta.url)),
) {
  const { packages } = JSON.parse(read(join(root, "package-lock.json")));
  const notices = ["Chausar UI · Third-party notices"];
  for (const path of Object.keys(packages).sort()) {
    const entry = packages[path];
    if (!path || entry.dev) continue;
    if (
      !/^(?:node_modules\/(?:@[\w.-]+\/)?[\w.-]+\/)*node_modules\/(?:@[\w.-]+\/)?[\w.-]+$/.test(
        path,
      ) ||
      path.split("/").some((part) => part === ".." || part === ".")
    )
      throw new Error("Unexpected package location in the UI lockfile.");
    const dir = join(root, path);
    if (entry.optional && !existsSync(dir)) continue;
    const pkg = JSON.parse(read(join(dir, "package.json")));
    if (
      path.split("node_modules/").at(-1) !== pkg.name ||
      pkg.version !== entry.version
    )
      throw new Error(
        "The installed UI packages differ from the lockfile. Run npm ci in ui.",
      );
    const name = pkg.name + "@" + pkg.version;
    const lic =
      typeof pkg.license === "string" ? pkg.license : pkg.license?.type;
    if (!lic || bad.test(lic))
      throw new Error("UI licence needs review: " + name);
    const files = readdirSync(dir, { withFileTypes: true })
      .filter(
        (f) =>
          f.isFile() && (licenceFile.test(f.name) || noticeFile.test(f.name)),
      )
      .map((f) => f.name)
      .sort();
    const terms = files.map((file) => read(join(dir, file)));
    if (!files.some((file) => licenceFile.test(file))) {
      // This release omits LICENSE. Its dist/index.js header points to
      // facebook/react's root MIT notice, also shipped with the React package.
      if (name !== "react-compiler-runtime@1.0.0" || lic !== "MIT")
        throw new Error("Missing licence text: " + name);
      terms.push(read(join(root, "node_modules/react/LICENSE")));
    }
    if (terms.some((text) => !text))
      throw new Error("Empty licence text: " + name);
    notices.push([name + " (" + lic + ")", ...terms].join("\n\n"));
  }
  return {
    count: notices.length - 1,
    text:
      notices.join("\n\n----------------------------------------\n\n") + "\n",
  };
}

if (
  process.argv[1] &&
  pathToFileURL(process.argv[1]).href === import.meta.url
) {
  console.log(uiNotices().count + " production packages checked");
}
