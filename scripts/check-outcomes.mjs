/** Match user outcomes to a Playwright JSON report and its fresh output directory. */
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { basename, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const guide = readFileSync(join(root, "docs/research/outcomes.md"), "utf8");
const rows = guide
  .split("\n")
  .filter((line) => line.startsWith("| "))
  .slice(2);
if (!rows.length) throw Error("No user outcomes found.");
const checks = new Map();
for (const line of rows) {
  const [entry, risk, file, n, proof] = line
    .slice(1, -1)
    .split("|")
    .map((s) => s.trim());
  const name = file + ".spec.ts";
  if (
    !entry ||
    !risk ||
    proof === undefined ||
    !/^[a-z0-9-]+$/.test(file) ||
    !/^[1-9]\d*$/.test(n) ||
    checks.has(name) ||
    !existsSync(join(root, "ui/tests/e2e", name))
  )
    throw Error("Check the outcome row for " + entry);
  checks.set(name, {
    entry,
    file,
    min: Number(n),
    proof: proof.split(" ").filter(Boolean),
    cases: new Map(),
  });
}

// Keep each source tied to an executable workflow, even when the test is renamed.
const args = process.argv.slice(2);
const scenarios = args[0] === "--scenarios";
const sources = readFileSync(
  join(
    root,
    "docs/research",
    scenarios ? "acceptance.md" : "feature-sources.md",
  ),
  "utf8",
);
const bySource = new Map();
for (const line of sources.split("\n")) {
  if (!line.startsWith("|") || /^\| ((?:Reference|Scenario) \||---)/.test(line))
    continue;
  const [source, task, file, next] = line
    .split("|")
    .slice(1, -1)
    .map((s) => s.trim());
  const key = scenarios
    ? source?.match(/^([A-K])\. .+$/)?.[1]
    : source?.match(/^\[[^\]]+\]\((https:\/\/[^)]+)\)$/)?.[1];
  const names = file?.split(",").map((id) => id.trim() + ".spec.ts");
  if (
    !key ||
    bySource.has(key) ||
    !task ||
    !next ||
    !names?.every((name) => checks.has(name)) ||
    new Set(names).size !== names.length
  ) {
    throw Error("Check the source and its desktop test for " + source);
  }
  bySource.set(key, { source, task, names, next });
}
if (scenarios && bySource.size !== 11)
  throw Error("Expected one row per acceptance scenario from A to K.");
if (!bySource.size) throw Error("No product references found.");

const grouped = scenarios || args[0] === "--references";
if (grouped) {
  args.shift();
  const selected = new Set([...bySource.values()].flatMap((row) => row.names));
  for (const name of checks.keys()) {
    if (!selected.has(name)) checks.delete(name);
  }
}
const markdown = args[0] === "--markdown";
if (markdown) {
  if (!grouped)
    throw Error("Choose --references or --scenarios before --markdown.");
  args.shift();
}
const [report, dir] = args;
if (report === "--files") {
  console.log([...checks.keys()].join(" "));
} else {
  if (!report || !dir)
    throw Error(
      "Give a Playwright JSON report and the fresh output directory.",
    );
  const data = JSON.parse(readFileSync(report, "utf8"));
  if (
    data.errors?.length ||
    data.stats?.unexpected ||
    data.stats?.flaky ||
    data.stats?.skipped
  )
    throw Error(
      "Resolve failed, flaky or skipped tests before accepting this run.",
    );
  function collect(suite) {
    for (const spec of suite.specs ?? []) {
      const check = checks.get(basename(spec.file ?? suite.file));
      if (!check) continue;
      const passed =
        spec.ok &&
        spec.tests?.length > 0 &&
        spec.tests.every(
          (test) =>
            test.expectedStatus === "passed" &&
            test.results.length === 1 &&
            test.results[0].status === "passed",
        );
      const id = spec.id || spec.line + " " + spec.title;
      check.cases.set(id, Boolean(passed && check.cases.get(id) !== false));
    }
    for (const child of suite.suites ?? []) collect(child);
  }
  collect(data);
  const folders = readdirSync(dir, { withFileTypes: true }).filter((f) =>
    f.isDirectory(),
  );
  const started = Date.parse(data.stats.startTime);
  if (!Number.isFinite(started)) throw Error("Missing test start time.");
  const failed = new Set();
  for (const { entry, file, min, proof, cases } of checks.values()) {
    const missing = proof.filter(
      (name) =>
        !folders.some((f) => {
          if (!f.name.startsWith(file + "-")) return false;
          const path = join(dir, f.name, name);
          if (!existsSync(path)) return false;
          const stat = statSync(path);
          return (
            stat.isFile() && stat.size > 0 && stat.mtimeMs >= started - 1000
          );
        }),
    );
    const ok =
      cases.size >= min &&
      [...cases.values()].every(Boolean) &&
      !missing.length;
    if (!markdown)
      console.log(
        ok ? "PASS" : "CHECK",
        entry,
        cases.size + "/" + min,
        missing.join(" "),
      );
    if (!ok) {
      failed.add(file + ".spec.ts");
      process.exitCode = 1;
    }
  }
  if (markdown) {
    console.log(scenarios ? "# Acceptance scenarios" : "# Feature references");
    console.log(
      "\nLocal run started " + new Date(started).toISOString() + ".\n",
    );
    console.log(
      "Counts show desktop test files that passed every required check. Several rows can use the same file. Live services and the remaining work need separate verification.\n",
    );
    console.log(
      "| " +
        (scenarios ? "Scenario" : "Reference") +
        " | Task | Local checks | Test files | Still to verify |",
    );
    console.log("| --- | --- | --- | --- | --- |");
    for (const { source, task, names, next } of bySource.values()) {
      const passed = names.filter((name) => !failed.has(name)).length;
      const tests = names.map(
        (name) => (failed.has(name) ? "**Check** " : "") + "`" + name + "`",
      );
      console.log(
        `| ${source} | ${task} | ${passed}/${names.length} | ${tests.join(", ")} | ${next} |`,
      );
    }
  }
}
