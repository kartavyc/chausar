import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import {
  copyFileSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { fileURLToPath } from "node:url";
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

test("the local report keeps each link, missing checks and remaining work visible", (t) => {
  const { run, report, setSources } = fixture(t);
  report([{ status: "passed" }]);
  const render = () =>
    run("--references", "--markdown", "result.json", "proof");
  const good = render();
  assert.equal(good.status, 0);
  for (const key of ["one", "two"]) {
    assert.ok(
      good.stdout.includes(
        "https://example.org/" +
          key +
          ") | Resume | 1/1 | `chat.spec.ts` | Inspect |",
      ),
    );
  }
  setSources("chat, work");
  const missing = render();
  assert.equal(missing.status, 1);
  assert.match(missing.stdout, /1\/2 .*\*\*Check\*\* `work.spec.ts`/);
  report([{ status: "failed" }, { status: "passed" }]);
  const retried = render();
  assert.equal(retried.status, 1);
  assert.match(retried.stdout, /0\/2 .*\*\*Check\*\* `chat.spec.ts`/);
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

test("the shared links and build directive each retain their desktop checks", () => {
  const guide = readFileSync(
    new URL("../docs/research/feature-sources.md", import.meta.url),
    "utf8",
  );
  // A valid but shortened table could otherwise drop an entire feature silently.
  function verify(title, links) {
    const section = guide.split("## " + title + "\n")[1]?.split("\n## ")[0];
    assert.ok(section, title);
    for (const link of links)
      assert.ok(
        section
          .split("\n")
          .some(
            (row) =>
              row.startsWith("| [") &&
              row.includes("](https://" + link + ") |"),
          ),
        "Missing desktop check for " + link,
      );
  }
  verify("Product links", [
    "github.com/nightly-labs/openbot",
    "open.bot/templates",
    "x.com/0penBot/status/2127741915059589159",
    "x.com/mardehaym/status/2130913771908694346",
    "x.com/LangChain/status/2130360468778999901",
    "x.com/HYhongyu8/status/2131232002020102507",
    "hermesagent.com/marketplace",
    "rerun.build",
    "www.ether.dev/intro/",
    "github.com/NVIDIA/auto-ontology",
    "x.com/anandv2409/status/2122374256952741988",
    "alexandria.firecrawl.dev/go/jobtools",
    "tryatria.com",
    "www.usebenson.com",
    "docs.nvidia.com/noca/docs/overview",
    "x.com/a_hafez12/status/2136872987408183405",
    "x.com/rileybrown/status/2137069986057175453",
    "x.com/mynameisyahia/status/2136600493916889221",
    "x.com/omarships/status/2136969224690217046",
    "x.com/0xcodez/status/2136936459206623630",
    "x.com/searchforryan/status/2136773531077599253",
    "x.com/spreadjam/status/2127504549909078019",
    "github.com/esmworks/openrustbot",
    "x.com/jeffyuchang/status/2135003463545192909",
  ]);
  verify("Agent harness reading list", [
    "ampcode.com/notes/how-to-build-an-agent",
    "minimal-agent.com/",
    "github.com/SWE-agent/mini-swe-agent",
    "github.com/shareAI-lab/learn-claude-code",
    "github.com/walkinglabs/learn-harness-engineering",
    "building-a-coding-agent-from-scratch-course.decodingai.com/",
    "vercel.com/academy/build-ai-agent-harness",
    "tej.as/blog/how-to-build-a-coding-agent-harness",
    "notesbylex.com/building-an-agent-harness-from-scratch",
    "mariozechner.at/posts/2025-11-30-pi-coding-agent/",
  ]);
  verify("Additional links from the build directive", [
    "github.com/openbot-hub/openbot",
    "open.bot",
    "github.com/NousResearch/hermes-agent",
    "github.com/openai/codex",
    "github.com/pingdotgg/t3code",
    "github.com/n8n-io/n8n",
  ]);
});

test("the desktop scenarios include every browser check cited by a top-priority OpenBot row", () => {
  const read = (path) =>
    JSON.parse(
      readFileSync(new URL("../ledger/" + path, import.meta.url), "utf8"),
    );
  const inventory = read("openbot-parity.json");
  const priority = new Set(
    inventory.filter((r) => r.priority === 1).map((r) => r.id),
  );
  const checks = read("status/desktop-comparison.json").OpenBot.checks;
  const expected = checks
    .filter((r) => priority.has(r.id) && r.file?.startsWith("ui/tests/e2e/"))
    .map((r) => r.file.slice("ui/tests/e2e/".length));
  assert.ok(expected.length > 0);
  const listed = spawnSync(
    process.execPath,
    [
      fileURLToPath(new URL("./check-outcomes.mjs", import.meta.url)),
      "--scenarios",
      "--files",
    ],
    { encoding: "utf8" },
  );
  assert.equal(listed.status, 0, listed.stderr);
  const selected = new Set(listed.stdout.trim().split(/\s+/));
  assert.deepEqual(
    expected.filter((name) => !selected.has(name)),
    [],
  );
});
