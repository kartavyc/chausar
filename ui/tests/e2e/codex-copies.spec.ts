import { createHash } from "node:crypto";
import { mkdirSync, writeFileSync, readFileSync, renameSync } from "node:fs";
import { join } from "node:path";
import type { CodexAction, CodexProgram, CodexRelease } from "@/contracts";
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
  let switchBusy = true;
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
              switch_busy: switchBusy,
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
  const dialog = page
    .getByRole("listitem")
    .filter({ has: page.getByRole("button", { name: /^(Get|Manage) Codex$/ }) });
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
  await expect(button("Use 0.182.0")).toBeDisabled();
  const busy = dialog
    .getByRole("status")
    .filter({ hasText: "Downloading another copy won’t pause messages" });
  await expect(busy).toBeVisible();
  switchBusy = false;
  await expect(button("Use 0.182.0")).toBeEnabled();
  await expect(busy).toHaveCount(0);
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

function stageCodexCopy(engineHome: string, release: CodexRelease) {
  const library = join(engineHome, "programs", "codex-copies");
  const root = join(library, release.sha256);
  const home = join(engineHome, "programs", "codex", "home");
  mkdirSync(home, { recursive: true });
  writeFileSync(join(home, "untouched"), "fixture");
  for (const dir of ["bin", "codex-path", "codex-resources"]) mkdirSync(join(root, dir), { recursive: true });
  const script = `#!/bin/sh
[ "$HOME" = "$CODEX_HOME" ] || exit 3
[ "$HOME" != "${home}" ] || exit 4
if [ "$1" = "--version" ]; then echo "codex-cli ${release.version}"; exit; fi
i=0
while IFS= read -r line; do
  case "$line" in
    *'"initialize"'*) result='{"userAgent":"chausar/${release.version} (test)"}';;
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
  return { library, root, home, copy: { release, hashes } };
}

// A pre-staged, invented Mac package goes through the real host operations.
// Supply provider detection without running any system programs.
test("the host switches a private copy, refuses changed files and keeps the saved sign-in folder", async ({
  page,
  fresh,
}) => {
  test.skip(process.platform !== "darwin", "Managed Codex is currently offered on Mac");
  const list = await fresh.call("providers.list");
  const release = { version: "0.183.0", sha256: "de".repeat(32), bytes: 400 };
  const { library, root, home, copy } = stageCodexCopy(fresh.home, release);
  writeFileSync(
    join(library, "library.json"),
    JSON.stringify({ revision: "before", selected: null, copies: [copy] }),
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

test("a restarted host recovers an interrupted download and rejects its stale review", async ({
  page,
  fresh,
}) => {
  test.skip(process.platform !== "darwin", "Managed Codex is currently offered on Mac");
  const list = await fresh.call("providers.list");
  const selected = { version: "0.183.0", sha256: "de".repeat(32), bytes: 400 };
  const interrupted = { version: "0.184.0", sha256: "ab".repeat(32), bytes: 125000000 };
  const replacement = { version: "0.185.0", sha256: "ac".repeat(32), bytes: 130000000 };
  await fresh.kill();
  const { library, home, copy } = stageCodexCopy(fresh.home, selected);
  const id = `get_${"1".repeat(32)}`;
  const partial = join(library, id, "download");
  mkdirSync(join(library, id));
  writeFileSync(partial, "partial package");
  writeFileSync(
    join(library, "library.json"),
    JSON.stringify({
      revision: "before",
      selected: selected.sha256,
      copies: [copy],
      download_attempt: { id, release: interrupted, outcome: "interrupted" },
    }),
  );
  // Model receipts left by the interrupted process and a completed check in another window.
  // Hourly checks are off, and only a request known to be stale can reach the download operation.
  const cacheOffer = (release: CodexRelease) => {
    const next = join(library, "release-checks-next.json");
    writeFileSync(
      next,
      JSON.stringify({
        hourly: false,
        next_check_at: null,
        active: null,
        last: { at: Date.now(), release },
        failures: 0,
      }),
    );
    renameSync(next, join(library, "release-checks.json"));
  };
  cacheOffer(interrupted);
  await fresh.restart();
  const state = {
    revision: "before",
    selected: selected.sha256,
    copies: [selected],
    download: null,
    download_recovery: { release: interrupted, outcome: "interrupted" },
  };
  expect(await fresh.call("providers.codex_status")).toMatchObject({ ...state, available: interrupted });

  const actions: CodexAction[] = [];
  const staleRequest = { action: "download", version: interrupted.version, sha256: interrupted.sha256 };
  let offerReplaced = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((message) => {
      const { op, id, input } = JSON.parse(String(message));
      if (op === "providers.detect") return socket.send(JSON.stringify({ id, ok: list }));
      if (op === "providers.codex_program") {
        actions.push(input);
        expect(offerReplaced, "A current offer must never reach the vendor download path").toBe(true);
        expect(input).toEqual(staleRequest);
      }
      host.send(message);
    });
    host.onMessage((msg) => socket.send(msg));
  });
  await fresh.open(page, "/settings/ai");
  await page.getByRole("button", { name: /^(Get|Manage) Codex$/ }).click();
  const panel = page
    .getByRole("listitem")
    .filter({ has: page.getByRole("button", { name: /^(Get|Manage) Codex$/ }) });
  const retry = panel.getByRole("button", { name: "Retry download", exact: true });
  const review = page.getByRole("dialog", { name: "Download Codex 0.184.0?" });
  await expect(panel.getByText("The download of Codex 0.184.0 was interrupted.")).toBeVisible();
  await expect(panel.getByText("Chausar copy · 0.183.0", { exact: true })).toBeVisible();
  await expect(panel.getByRole("progressbar")).toHaveCount(0);
  await retry.click();
  await expect(review.getByText(/download 125\.0 MB from GitHub and verify the files/)).toBeVisible();
  expect(actions).toEqual([]);

  cacheOffer(replacement);
  offerReplaced = true;
  expect(await fresh.call("providers.codex_status")).toMatchObject({ ...state, available: replacement });
  await review.getByRole("button", { name: "Download copy" }).click();
  await expect(panel.getByRole("alert")).toContainText("The Codex choices changed");
  const downloadNew = panel.getByRole("button", { name: "Download 0.185.0", exact: true });
  await expect(downloadNew).toBeVisible();
  await expect(retry).toHaveCount(0);
  await expect(panel.getByRole("button", { name: /^Use 0\.18[45]\.0$/ })).toHaveCount(0);
  await downloadNew.click();
  const newReview = page.getByRole("dialog", { name: "Download Codex 0.185.0?" });
  await expect(newReview.getByText(/download 130\.0 MB from GitHub and verify the files/)).toBeVisible();
  await newReview.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(newReview).toBeHidden();
  expect(actions).toEqual([staleRequest]);
  expect(await fresh.call("providers.codex_status")).toMatchObject({ ...state, available: replacement });
  expect(readFileSync(partial, "utf8")).toBe("partial package");
  expect(readFileSync(join(home, "untouched"), "utf8")).toBe("fixture");
});

// The vendor transfer is represented by pending requests and a failure response.
test("cancel and failure require fresh download consent, and cancel targets the current attempt", async ({
  fresh,
  page,
}, info) => {
  const list = await fresh.call("providers.list");
  const actions: CodexAction[] = [];
  const release = { version: "0.181.0", sha256: "ef".repeat(32), bytes: 200000000 };
  const initial = { version: release.version, received: 50000000, total: release.bytes, id: "download_2" };
  const retry = { ...initial, received: 100000000, id: "download_3" };
  let download: CodexProgram["download"] = initial;
  let recovery: CodexProgram["download_recovery"] = null;
  let finishRetry: (() => void) | undefined;
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((message) => {
      const { op, id, input } = JSON.parse(String(message));
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id, ok }));
      if (op === "providers.detect") return reply(list);
      const status = () => ({
        revision: "start",
        system_found: true,
        copies: [],
        available: release,
        download,
        download_recovery: recovery,
      });
      if (op === "providers.codex_status") return reply(status());
      if (op !== "providers.codex_program") return host.send(message);
      const action = input as CodexAction;
      actions.push(action);
      if (action.action === "cancel") {
        expect(action).toEqual({ action: "cancel", id: download?.id });
        download = null;
        recovery = { release, outcome: "cancelled" };
        finishRetry?.();
        finishRetry = undefined;
        return reply(status());
      }
      expect(action).toEqual({ action: "download", version: release.version, sha256: release.sha256 });
      if (recovery?.outcome === "cancelled") {
        recovery = { release, outcome: "failed" };
        return socket.send(
          JSON.stringify({
            id,
            error: {
              code: "unavailable",
              message: "Could not reach the official Codex release on GitHub. Try again later.",
            },
          }),
        );
      }
      expect(recovery?.outcome).toBe("failed");
      download = retry;
      recovery = null;
      finishRetry = () => reply(status());
    });
    host.onMessage((msg) => socket.send(msg));
  });
  await fresh.open(page, "/settings/ai");
  const trigger = page.getByRole("button", { name: /^(Get|Manage) Codex$/ });
  await expect(page.getByRole("progressbar", { name: "Downloading Codex" })).toHaveAttribute(
    "aria-valuenow",
    "25",
  );
  await trigger.click();
  const panel = page
    .getByRole("listitem")
    .filter({ has: page.getByRole("button", { name: /^(Get|Manage) Codex$/ }) });
  const progress = panel.getByRole("progressbar", { name: "Downloading Codex" });
  const cancel = panel.getByRole("button", { name: "Cancel download", exact: true });
  const tryAgain = panel.getByRole("button", { name: "Retry download", exact: true });
  const review = page.getByRole("dialog", { name: "Download Codex 0.181.0?" });
  await expect(progress).toHaveAttribute("aria-valuenow", "25");
  await page.screenshot({ path: info.outputPath("progress.png") });
  await cancel.click();
  await expect(panel.getByText("The download of Codex 0.181.0 was cancelled.")).toBeVisible();
  await expect(progress).toHaveCount(0);
  const firstCancel = { action: "cancel", id: initial.id };
  const retryRequest = { action: "download", version: release.version, sha256: release.sha256 };
  await tryAgain.click();
  await expect(review.getByText(/download 200\.0 MB from GitHub and verify the files/)).toBeVisible();
  expect(actions).toEqual([firstCancel]);
  await review.getByRole("button", { name: "Cancel", exact: true }).click();
  await expect(review).toBeHidden();
  await tryAgain.click();
  expect(actions).toEqual([firstCancel]);
  await review.getByRole("button", { name: "Download copy" }).click();
  await expect(panel.getByRole("alert")).toContainText("Could not reach the official Codex release");
  await expect(panel.getByText("The download of Codex 0.181.0 could not be completed.")).toBeVisible();
  await expect(panel.getByText("You can keep using the current Codex copy.")).toBeVisible();

  await tryAgain.click();
  await expect(review).toBeVisible();
  expect(actions).toEqual([firstCancel, retryRequest]);
  await review.getByRole("button", { name: "Download copy" }).click();
  await expect(progress).toHaveAttribute("aria-valuenow", "50");
  await cancel.click();
  await expect(panel.getByText("The download of Codex 0.181.0 was cancelled.")).toBeVisible();
  await expect(progress).toHaveCount(0);
  await expect(panel.getByText("System copy", { exact: true })).toBeVisible();
  await expect(panel.getByRole("heading", { name: "Saved in Chausar" })).toHaveCount(0);
  expect(actions).toEqual([firstCancel, retryRequest, retryRequest, { action: "cancel", id: retry.id }]);
});

test("a paired owner cannot see Codex host controls", async ({ fresh, page }) => {
  const list = await fresh.call("providers.list");
  const requested: string[] = [];
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    socket.onMessage((message) => {
      const { op, id } = JSON.parse(String(message));
      if (op === "providers.detect") return socket.send(JSON.stringify({ id, ok: list }));
      if (op === "people.me")
        return socket.send(JSON.stringify({ id, ok: { role: "owner", device_id: "owner-at-home" } }));
      if (op === "providers.codex_status" || op === "providers.codex_program") {
        requested.push(op);
        return socket.send(JSON.stringify({ id, error: { code: "denied", message: "Host owner only" } }));
      }
      host.send(message);
    });
    host.onMessage((msg) => socket.send(msg));
  });
  await fresh.open(page, "/settings/ai");
  await expect(page.getByRole("heading", { name: "Which AI should do the work?" })).toBeVisible();
  await expect(page.getByText("Codex", { exact: true }).first()).toBeVisible();
  await expect(page.getByRole("button", { name: /^(Get|Manage) Codex$/ })).toHaveCount(0);
  expect(requested).toEqual([]);
});
