import assert from "node:assert/strict";
import { existsSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { test } from "node:test";
import { config, launch, operations, profile } from "./dev-profile.mjs";

const engine = resolve(
  process.env.CHAUSAR_BIN || "target-infra/debug/chausar" + (process.platform === "win32" ? ".exe" : ""),
);
const built = () => ({ engine });
function checkout(t) {
  const path = mkdtempSync(join(tmpdir(), "worktree-"));
  t.after(() => rmSync(path, { recursive: true, force: true }));
  return path;
}

test("profiles are private, stable and discard inherited account settings", (t) => {
  const folder = checkout(t);
  const p = profile(folder);
  assert.deepEqual(profile(folder), p);
  assert.notEqual(profile(checkout(t)).id, p.id);
  assert.equal(p.env.CHAUSAR_HOME, p.home);
  assert.equal(p.env.CHAUSAR_KEY, "file");
  assert.equal(p.env.CODEX_HOME, join(p.path, "codex"));
  for (const key of [
    "CHAUSAR_URL",
    "CHAUSAR_LIVE_CODEX_HOME",
    "OPENAI_API_KEY",
    "SSH_AUTH_SOCK",
    "TAURI_CONFIG",
    "NODE_OPTIONS",
  ]) {
    assert.equal(key in p.env, false);
  }
  const settings = config({ ...p, source: resolve(".") });
  assert.equal(settings.identifier, "dev.chausar.worktree.p" + p.id);
  assert.equal(settings.app.withGlobalTauri, false);
  assert.doesNotMatch(settings.app.security.csp, /https:|wss:/);
  writeFileSync(join(p.path, "checkout"), "somewhere else");
  assert.throws(() => profile(folder), /another checkout/);
});

test(
  "an existing folder linked to another profile is refused",
  { skip: process.platform === "win32" },
  (t) => {
    const home = checkout(t);
    const wrong = checkout(t);
    symlinkSync(wrong, join(home, ".run"));
    assert.throws(() => profile(home), /private directory/);
  },
);

test("two checkouts can run concurrently and reopening keeps sample edits", async (t) => {
  const one = profile(checkout(t));
  const two = profile(checkout(t));
  const path = "Launch notes.md";
  const read = (link) => operations(link)("files.read", { path }, link.workspace);
  let original;
  await launch(one, built, async (first) => {
    original = first.workspace;
    assert.match((await read(first)).text, /pottery class/);
    await assert.rejects(launch(one, built, assert.fail), /Another development window/);
    await operations(first)("files.write", { path, text: "Edited locally" }, original);
    await operations(first)("files.write", { path: "Private.md", text: "First checkout only" }, original);
    await launch(two, built, async (second) => {
      assert.notEqual(first.url, second.url);
      assert.ok(first.token !== second.token);
      assert.notEqual(original, second.workspace);
      assert.match((await read(second)).text, /pottery class/);
      await assert.rejects(operations(second)("files.read", { path: "Private.md" }, second.workspace));
      await assert.rejects(operations({ url: first.url, token: second.token })("workspaces.list"));
    });
    assert.equal(existsSync(join(two.home, "engine.json")), false);
    assert.equal(
      (await operations(first)("files.read", { path: "Private.md" }, original)).text,
      "First checkout only",
    );
  });
  await launch(one, built, async (reopened) => {
    const call = operations(reopened);
    assert.equal(original, reopened.workspace);
    assert.equal((await read(reopened)).text, "Edited locally");
    assert.equal((await call("workspaces.list")).filter((w) => w.name === "Cedar Studio · sample").length, 1);
    assert.equal((await call("agents.list", {}, original)).filter((a) => a.name === "Mira").length, 1);
    assert.equal((await call("files.read", { path: "Private.md" }, original)).text, "First checkout only");
  });
  for (const p of [one, two]) {
    assert.equal(existsSync(join(p.home, "engine.json")), false);
    assert.equal(existsSync(join(p.path, "launch")), false);
    assert.equal(readFileSync(join(p.path, "seeded"), "utf8").length > 0, true);
  }
});

test("failed launches stop the engine and free the profile", async (t) => {
  const p = profile(checkout(t));
  await assert.rejects(
    launch(p, built, () => {
      throw new Error("Window error");
    }),
    /Window error/,
  );
  assert.equal(existsSync(join(p.home, "engine.json")), false);
  assert.equal(existsSync(join(p.path, "launch")), false);
});
