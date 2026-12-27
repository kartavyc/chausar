// Offline compatibility check. Never install, fetch or print manifest contents.
import { lstatSync, readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import {
  maxPluginBytes,
  pluginPlan,
} from "../ui/src/features/connections/plugin-file.ts";

const [, , root, count, supported] = process.argv;
if (!root || !!count !== !!supported) {
  console.error(
    "Usage: node --experimental-strip-types scripts/check-plugin-files.mjs path/to/plugins [total supported]",
  );
  process.exit(2);
}
const summary = {
  total: 0,
  supported: 0,
  browser: 0,
  key: 0,
  either: 0,
  unspecified: 0,
  skipped: {},
};
for (const entry of readdirSync(root, { withFileTypes: true })) {
  if (!entry.isDirectory()) continue;
  const file = join(root, entry.name, "plugin.json");
  summary.total++;
  let result = "unreadable";
  try {
    const stat = lstatSync(file);
    if (stat.isFile())
      result =
        stat.size <= maxPluginBytes
          ? pluginPlan(readFileSync(file, "utf8"))
          : "size";
  } catch {
    // Only record the count. A path can contain private information too.
  }
  if (typeof result === "string") {
    summary.skipped[result] = (summary.skipped[result] ?? 0) + 1;
  } else {
    summary.supported++;
    const type = result.login
      ? result.fields.length
        ? "either"
        : "browser"
      : result.fields.length
        ? "key"
        : "unspecified";
    summary[type]++;
  }
}
console.log(JSON.stringify(summary));
if (
  !summary.total ||
  (count &&
    (summary.total !== Number(count) ||
      summary.supported !== Number(supported)))
)
  process.exitCode = 1;
