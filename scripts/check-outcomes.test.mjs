import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

function fixture(t) {
  const root = mkdtempSync(join(tmpdir(), "chausar-outcomes-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  for (const folder of ["scripts", "docs/research", "ui/tests/e2e", "proof"])
    mkdirSync(join(root, folder), { recursive: true });
  const script = join(root, "scripts/check-outcomes.mjs");
  copyFileSync(new URL("./check-outcomes.mjs", import.meta.url), script);
  for (const name of ["chat", "work"])
    writeFileSync(join(root, "ui/tests/e2e", name + ".spec.ts"), "");
  const header =
    "| Entry | Risk | Test | Minimum | Proof |\n| --- | --- | --- | --- | --- |\n";
  writeFileSync(
    join(root, "docs/research/outcomes.md"),
    header + "| Chat | Resume | chat | 1 | |\n| Work | Stop | work | 1 | |\n",
  );
  const setSources = (name) =>
    writeFileSync(
      join(root, "docs/research/feature-sources.md"),
      ["one", "two"]
        .map(
          (id) =>
            `| [${id}](https://example.org/${id}) | Resume | ${name} | Inspect |\n`,
        )
        .join(""),
    );
  setSources("chat");
  const run = (...args) =>
    spawnSync(process.execPath, [script, ...args], {
      cwd: root,
      encoding: "utf8",
    });
  const report = (results) =>
    writeFileSync(
      join(root, "result.json"),
      JSON.stringify({
        stats: { startTime: new Date().toISOString() },
        specs: [
          {
            id: "turn",
            ok: true,
            file: "chat.spec.ts",
            tests: [{ expectedStatus: "passed", results }],
          },
        ],
      }),
    );
  return { root, run, setSources, report };
}

test("two references can use the same check without reducing the release suite", (t) => {
  const { run, report } = fixture(t);
  assert.equal(run("--references", "--files").stdout.trim(), "chat.spec.ts");
  assert.equal(run("--files").stdout.trim(), "chat.spec.ts work.spec.ts");
  report([{ status: "passed" }]);
  assert.equal(run("--references", "result.json", "proof").status, 0);
  assert.match(run("result.json", "proof").stdout, /CHECK Work/);
  report([{ status: "failed" }, { status: "passed" }]);
  assert.equal(run("--references", "result.json", "proof").status, 1);
});

test("a removed reference check cannot silently disappear from the run", (t) => {
  const { setSources, run } = fixture(t);
  setSources("retired");
  const result = run("--files");
  assert.notEqual(result.status, 0);
  assert.match(result.stderr, /Check the source and its desktop test/);
});

test("every workflow for a source must exist and run once", (t) => {
  const { setSources, run } = fixture(t);
  setSources("chat, work");
  assert.equal(
    run("--references", "--files").stdout.trim(),
    "chat.spec.ts work.spec.ts",
  );
  for (const invalid of ["chat, retired", "chat, chat", "chat,"]) {
    setSources(invalid);
    assert.notEqual(run("--references", "--files").status, 0);
  }
});

test("all eleven scenarios must exist and point to known checks", (t) => {
  const { root, run } = fixture(t);
  const path = join(root, "docs/research/acceptance.md");
  const writeRows = (ids) =>
    writeFileSync(
      path,
      [...ids]
        .map((id) => "| " + id + ". Task | Review | work, chat | Inspect |")
        .join("\n"),
    );
  const list = () => run("--scenarios", "--files");
  writeRows("ABCDEFGHIJK");
  assert.equal(list().stdout.trim(), "chat.spec.ts work.spec.ts");
  writeRows("ABCDEFGHIJ");
  assert.notEqual(list().status, 0);
  writeRows("ABCDEFGHIJJ");
  assert.notEqual(list().status, 0);
});
