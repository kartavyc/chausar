import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { test, expect } from "./fixtures";

// The two provider operations are intercepted in both directions. No vendor
// request, program start or account lookup. The shell and UI are the real ones.
test("a Codex download needs a separate switch, and the previous choice remains available", async ({
  page,
  fresh,
}, info) => {
  // Settings normally checks providers on opening. Never start anything installed on this Mac.
  const providers = await fresh.call("providers.list");
  const called: string[] = [];
  const release = { version: "0.182.0", sha256: "ab".repeat(32), bytes: 123400000 };
  let downloaded = false;
  let selected = false;
  let checked = false;
  let revision = "first";
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((message) => {
      const { op, id, input } = JSON.parse(String(message));
      if (op === "providers.detect") return socket.send(JSON.stringify({ id, ok: providers }));
      if (op !== "providers.codex_status" && op !== "providers.codex_program") return host.send(message);
      const send = () =>
        socket.send(
          JSON.stringify({
            id,
            ok: {
              revision,
              system_found: true,
              selected: selected ? release.sha256 : null,
              available: checked ? release : null,
              copies: downloaded ? [release] : [],
              download: null,
            },
          }),
        );
      if (op === "providers.codex_status") return send();
      called.push(input.action);
      switch (input.action) {
        case "check":
          checked = true;
          break;
        case "download":
          expect(input).toEqual({ action: "download", version: release.version, sha256: release.sha256 });
          downloaded = true;
          revision = "second";
          break;
        case "use":
          expect(input).toEqual({ action: "use", revision, sha256: release.sha256 });
          selected = true;
          revision = "third";
          break;
        case "use_system":
          expect(input).toEqual({ action: "use_system", revision });
          selected = false;
          revision = "fourth";
          break;
        case "remove":
          expect(selected).toBe(false);
          expect(input).toEqual({ action: "remove", revision, sha256: release.sha256 });
          downloaded = false;
          revision = "fifth";
          break;
        default:
          throw new Error("Unexpected action");
      }
      send();
    });
    host.onMessage((msg) => socket.send(msg));
  });
  await fresh.open(page, "/settings/ai");
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await page.getByRole("button", { name: /^(Get|Manage) Codex$/ }).click();
  const dialog = page.getByRole("dialog", { name: "Codex on this Mac" });
  await expect(dialog).toBeVisible();
  expect(called).toEqual([]);
  await dialog.getByRole("button", { name: "Check for updates" }).click();
  await button("Download 0.182.0").click();
  expect(called).toEqual(["check"]);
  await page
    .getByRole("dialog", { name: "Download Codex 0.182.0?" })
    .getByRole("button", { name: "Download copy" })
    .click();
  await expect(button("Use 0.182.0")).toBeVisible();
  expect(called).toEqual(["check", "download"]);
  await page.screenshot({ path: info.outputPath("codex-copy.png") });
  await button("Use 0.182.0").click();
  await expect(button("Use system copy")).toBeVisible();
  await expect(button("Remove 0.182.0")).toHaveCount(0);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.screenshot({ path: info.outputPath("codex-mobile.png") });
  await button("Use system copy").click();
  await button("Remove 0.182.0").click();
  await button("Remove copy").click();
  await expect(button("Download 0.182.0")).toBeVisible();
  expect(called).toEqual(["check", "download", "use", "use_system", "remove"]);
});

// A pre-staged, invented Mac package goes through the real host operations.
// Supply the two provider-list reads without running any system programs.
test("the host switches a private copy, refuses changed files and keeps the saved sign-in folder", async ({
  page,
  fresh,
}) => {
  test.skip(process.platform !== "darwin", "Managed Codex is currently offered on Mac");
  const list = await fresh.call("providers.list");
  const release = { version: "0.183.0", sha256: "de".repeat(32), bytes: 400 };
  const library = join(fresh.home, "programs", "codex-copies");
  const root = join(library, release.sha256);
  const home = join(fresh.home, "programs", "codex", "home");
  mkdirSync(home, { recursive: true });
  writeFileSync(join(home, "untouched"), "fixture");
  for (const dir of ["bin", "codex-path", "codex-resources"]) mkdirSync(join(root, dir), { recursive: true });
  const script = `#!/bin/sh
[ "$HOME" = "$CODEX_HOME" ] || exit 3
[ "$HOME" != "${home}" ] || exit 4
if [ "$1" = "--version" ]; then echo "codex-cli 0.183.0"; exit; fi
i=0
while IFS= read -r line; do
  case "$line" in
    *'"initialize"'*) result='{"userAgent":"chausar/0.183.0 (test)"}';;
    *'"initialized"'*) continue;;
    *'"config/read"'*) result='{"config":{"cli_auth_credentials_store":"file"}}';;
    *) exit 5;;
  esac
  i=$((i+1))
  printf '{"id":%s,"result":%s}\\n' "$i" "$result"
done
`;
  const files = {
    "bin/codex": script,
    "bin/codex-code-mode-host": "helper",
    "codex-path/rg": "search",
    "codex-package.json": JSON.stringify({
      layoutVersion: 1,
      variant: "codex",
      version: release.version,
      target: process.arch === "arm64" ? "aarch64-apple-darwin" : "x86_64-apple-darwin",
      entrypoint: "bin/codex",
      pathDir: "codex-path",
      resourcesDir: "codex-resources",
    }),
  };
  const hashes: Record<string, string> = {};
  for (const [name, bytes] of Object.entries(files)) {
    writeFileSync(join(root, name), bytes, { mode: 0o700 });
    hashes[name] = createHash("sha256").update(bytes).digest("hex");
  }
  writeFileSync(
    join(library, "library.json"),
    JSON.stringify({ revision: "before", selected: null, copies: [{ release, hashes }] }),
  );
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((message) => {
      const { op, id, input } = JSON.parse(String(message));
      if (op === "providers.detect") return socket.send(JSON.stringify({ id, ok: list }));
      if (op === "providers.codex_program" && !["use", "use_system", "remove"].includes(input.action))
        throw new Error("Unexpected remote action");
      host.send(message);
    });
    host.onMessage((msg) => socket.send(msg));
  });
  await fresh.open(page, "/settings/ai");
  const open = page.getByRole("button", { name: /^(Get|Manage) Codex$/ });
  await open.click();
  const use = page.getByRole("button", { name: "Use 0.183.0" });
  await use.click();
  const status = async () =>
    (await fresh.call("providers.codex_status")) as { selected?: string; revision: string };
  await expect.poll(async () => (await status()).selected).toBe(release.sha256);
  const active = await status();
  await expect(
    fresh.call("providers.codex_program", {
      action: "remove",
      revision: active.revision,
      sha256: release.sha256,
    }),
  ).rejects.toThrow(/Switch to a different/);
  await fresh.call("providers.codex_program", { action: "use_system", revision: active.revision });
  writeFileSync(join(root, "codex-path", "rg"), "edited");
  await page.reload();
  await open.click();
  await use.click();
  await expect(page.getByRole("alert").filter({ hasText: "did not pass verification" })).toBeVisible();
  expect((await status()).selected).toBeFalsy();
  expect(readFileSync(join(home, "untouched"), "utf8")).toBe("fixture");
});

test("cancel targets the active download and paired owners never see host controls", async ({
  fresh,
  page,
}, info) => {
  const list = await fresh.call("providers.list");
  const actions: string[] = [];
  let paired = false;
  let reads = 0;
  let running = true;
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((message) => {
      const { op, id, input } = JSON.parse(String(message));
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id, ok }));
      if (op === "providers.detect") return reply(list);
      if (op === "people.me" && paired) return reply({ role: "owner", device_id: "owner-at-home" });
      if (op === "providers.codex_status" || op === "providers.codex_program") {
        if (op === "providers.codex_status") reads++;
        if (op === "providers.codex_program") {
          actions.push(input.action);
          expect(input).toEqual({ action: "cancel", id: "download_2" });
          running = false;
        }
        return reply({
          revision: "start",
          system_found: false,
          copies: [],
          download: running
            ? { version: "0.181.0", received: 50000000, total: 200000000, id: "download_2" }
            : null,
        });
      }
      host.send(message);
    });
    host.onMessage((msg) => socket.send(msg));
  });
  await fresh.open(page, "/settings/ai");
  const trigger = page.getByRole("button", { name: /^(Get|Manage) Codex$/ });
  await expect(trigger).toContainText("25%");
  await trigger.click();
  const progress = page.getByRole("progressbar", { name: "Downloading Codex" });
  await expect(progress).toHaveAttribute("aria-valuenow", "25");
  await page.screenshot({ path: info.outputPath("progress.png") });
  await page.getByRole("button", { name: "Cancel download" }).click();
  await expect(progress).not.toBeVisible();
  expect(actions).toEqual(["cancel"]);
  paired = true;
  await page.reload();
  await expect(page.getByRole("heading", { name: "Which AI should do the work?" })).toBeVisible();
  const before = reads;
  await expect(page.getByText("Codex", { exact: true }).first()).toBeVisible();
  await expect(trigger).toHaveCount(0);
  expect(reads).toBe(before);
});
