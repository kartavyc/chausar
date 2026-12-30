import { mkdirSync } from "node:fs";
import { expect, test as base, type Page } from "@playwright/test";
import type { OpenCodeProgram, Provider } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { startEngine, type World } from "./engine";
import { testPort } from "./loopback";

const release = { version: "2.4.5", digest: "42".repeat(32), bytes: 117366346 };
const program = "providers.opencode_program";
const download = { op: program, input: { action: "download", ...release } };
const use = { op: program, input: { action: "use", digest: release.digest, revision: "saved" } };
const warning = "Opening this fixture program gives it access to your files.";
const model = "opencode/beam-free";
const test = base.extend<{ engine: World }>({
  // oxlint-disable-next-line no-empty-pattern
  engine: async ({}, give, info) => {
    const home = info.outputPath("home");
    mkdirSync(home, { recursive: true });
    const engine = await startEngine(testPort(120 + info.workerIndex), { env: { HOME: home, PATH: home } });
    try {
      await give(engine);
    } finally {
      engine.stop();
    }
  },
});

// Keep the real desktop bridge, workspace, owner and operation registry. No provider
// operation reaches the engine, including an unexpected discovery, test or grant.
async function setup(page: Page, engine: World) {
  const ws = (await engine.call("workspaces.create", { name: "Fern Prints", kind: "business" })) as {
    id: string;
  };
  const calls: unknown[] = [];
  let current: Provider = {
    id: "opencode",
    name: "OpenCode",
    kind: "program",
    state: "not_installed",
    fix: { kind: "install", label: "Install OpenCode", url: "https://example.invalid/instructions" },
    before_connect: warning,
    works_here: false,
    connected: false,
    default: false,
    custom: false,
    models: [],
    limits: [],
  };
  const plan = { ...current, id: "claude", name: "Claude Code", state: "off", fix: null };
  const status: OpenCodeProgram = {
    revision: "empty",
    baseline: release,
    copies: [],
    system_found: false,
    switch_busy: false,
    release_check: {
      hourly: false,
      preference: "manual",
      automatic_downloads: false,
      outcome: "never",
      last_checked_at: null,
      next_check_at: null,
    },
  };
  let finish: (() => void) | undefined;
  await page.context().route("**/*", (route) => {
    calls.push("Unexpected network request");
    return route.abort();
  });
  await desktopComputers(page, engine, ws.id, []);
  await page.routeWebSocket(/.*/, (socket) => {
    if (socket.url() !== engine.url.replace("http:", "ws:") + "/rpc") {
      calls.push("Unexpected socket");
      return socket.close();
    }
    const host = socket.connectToServer();
    host.onMessage((message) => socket.send(message));
    socket.onMessage((message) => {
      const { id, op, input } = JSON.parse(String(message));
      if (!op?.startsWith("providers.")) return host.send(message);
      const reply = (ok: unknown) => socket.send(JSON.stringify({ id, ok }));
      if (op === "providers.list") return reply([plan, current]);
      if (op === "providers.choices") return reply({});
      if (op === "providers.opencode_status") return reply(status);
      calls.push({ op, input });
      if (op === program && input.action === "download") {
        // The download call stays pending while the screen polls for bytes.
        status.download = {
          id: "transfer-a",
          version: release.version,
          received: 30000000,
          total: release.bytes,
        };
        finish = () => {
          status.download = null;
          status.copies = [release];
          status.revision = "saved";
          reply(status);
        };
        return;
      }
      if (op === program && input.action === "cancel") {
        status.download = null;
        status.download_recovery = { release, outcome: "cancelled" };
        return reply(status);
      }
      if (op === program && input.action === "use") {
        status.selected = release.digest;
        status.revision = "selected";
        current = { ...current, state: "off", fix: null };
        return reply(status);
      }
      if (op === "providers.connect") {
        current = {
          ...current,
          state: "unhealthy",
          connected: true,
          default: true,
          work_revision: "listed",
          models: [{ id: model, name: "Beam", capabilities: {} }],
        };
        return reply(current);
      }
      socket.send(JSON.stringify({ id, error: { code: "denied", message: "Unexpected provider action" } }));
    });
  });
  const main = page.getByRole("main");
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  await page.goto("http://tauri.localhost/");
  const noPlan = button("No AI plan");
  await expect(noPlan).toHaveAccessibleDescription(
    "Set up OpenCode to look for models that don’t need a key.",
  );
  await noPlan.press("Enter");
  await expect(main.getByRole("heading", { name: "Without an AI plan" })).toBeFocused();
  await expect(main).toContainText("Choose Get OpenCode to review the download.");
  await expect(button("Get OpenCode")).toHaveClass(/\bbg-accent\s/);
  await expect(button("Set up OpenCode")).not.toHaveClass(/\bbg-accent\s/);
  await button("Get OpenCode").press("Enter");
  const offer = button("Download 2.4.5");
  await offer.press("Enter");
  const review = page.getByRole("dialog", { name: "Download OpenCode 2.4.5?" });
  await expect(review).toContainText("117.4 MB from npm");
  await expect(review).toContainText("stays inactive until you choose it");
  await page.keyboard.press("Escape");
  await expect(review).toHaveCount(0);
  await expect(offer).toBeFocused();
  expect(calls).toEqual([]);
  return {
    main,
    button,
    calls,
    offer,
    review,
    finish: () => {
      if (!finish) throw new Error("No OpenCode download is running");
      finish();
    },
  };
}

test("a narrow Hindi desktop resumes the same download and cancels only that attempt", async ({
  page,
  engine,
}, info) => {
  await page.setViewportSize({ width: 320, height: 720 });
  const { main, button, calls, offer } = await setup(page, engine);
  await offer.press("Enter");
  await button("Download copy").press("Enter");
  await expect(main.getByRole("progressbar", { name: "Downloading OpenCode" })).toHaveAttribute(
    "aria-valuenow",
    "25",
  );
  await expect(main).toContainText("30.0 of 117.4 MB");
  await main.getByRole("radio", { name: "हिन्दी" }).click();
  await page.reload();
  const bar = main.getByRole("progressbar", { name: "OpenCode डाउनलोड हो रहा है" });
  await expect(bar).toHaveAttribute("aria-valuenow", "25");
  await expect(main).toContainText("117.4 में से 30.0 एमबी");
  await expect(main).toContainText("डाउनलोड की प्रगति नीचे देखें।");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  const stop = button("डाउनलोड रद्द करें");
  await stop.evaluate((el) => el.scrollIntoView({ block: "center" }));
  await expect(bar).toBeInViewport();
  await expect(stop).toBeInViewport();
  expect(await main.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1);
  await page.screenshot({ path: info.outputPath("opencode-progress-hi.png"), animations: "disabled" });
  expect(calls).toEqual([download]);
  await stop.press("Enter");
  await expect(main).toContainText("OpenCode 2.4.5 का डाउनलोड रद्द हो गया।");
  await expect(bar).toHaveCount(0);
  await button("OpenCode डाउनलोड करें").press("Enter");
  await expect(button("फिर से डाउनलोड करें")).toBeEnabled();
  expect(calls).toEqual([download, { op: program, input: { action: "cancel", id: "transfer-a" } }]);
});

test("saving and selecting a Mac copy each stop before the next OpenCode consent", async ({
  page,
  engine,
}, info) => {
  const { main, button, calls, offer, review, finish } = await setup(page, engine);
  const stage = main.locator('[aria-current="step"]');
  const check = button("Check OpenCode models");
  await offer.press("Enter");
  await expect(review).toBeVisible();
  await page.screenshot({ path: info.outputPath("opencode-review-en.png"), animations: "disabled" });
  await button("Download copy").press("Enter");
  await expect(main.getByRole("progressbar")).toBeVisible();
  await expect(offer).toBeDisabled();
  finish();
  const select = button("Use 2.4.5");
  await expect(select).toBeEnabled();
  await expect(stage).toContainText("Install");
  await expect(check).toHaveCount(0);
  await select.press("Enter");
  const switchCopy = page.getByRole("dialog", { name: "Switch OpenCode for all workspaces?" });
  await expect(switchCopy).toContainText("No message will be sent.");
  await page.keyboard.press("Escape");
  await expect(switchCopy).toHaveCount(0);
  await expect(select).toBeFocused();
  // Returning after a completed transfer must still require an explicit choice.
  await page.reload();
  await expect(stage).toContainText("Install");
  await expect(check).toHaveCount(0);
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await expect(main).toContainText("OpenCode is downloaded. Choose a copy to use on this Mac.");
  await button("Choose a copy").press("Enter");
  await expect(select).toBeEnabled();
  await select.evaluate((el) => el.scrollIntoView({ block: "center" }));
  await page.screenshot({ path: info.outputPath("opencode-saved-en.png"), animations: "disabled" });
  expect(calls).toEqual([download]);
  await select.press("Enter");
  const agree = switchCopy.getByRole("button", { name: "Use 2.4.5" });
  await expect(agree).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(switchCopy).toHaveCount(0);
  await expect(stage).toContainText("Models");
  await expect(check).toBeEnabled();
  await page.reload();
  await expect(main).toContainText("Checking the list sends no test message.");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await check.press("Enter");
  const access = page.getByRole("dialog", { name: "Before you connect OpenCode" });
  await expect(access).toContainText(warning);
  await expect(button("Cancel")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(check).toBeFocused();
  expect(calls).toEqual([download, use]);
  await check.press("Enter");
  await expect(access.getByRole("button", { name: "Cancel" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(button("Agree and connect")).toBeFocused();
  await page.keyboard.press("Enter");
  const models = page.getByRole("dialog", { name: "Choose a model from OpenCode" });
  await expect(models).toContainText("A test sends one short message to OpenCode. It may cost money");
  const send = button("Test and use by default");
  await expect(send).toBeDisabled();
  const beam = models.getByRole("radio", { name: /Beam/ });
  await beam.press("Space");
  await expect(beam).toBeChecked();
  await expect(send).toBeEnabled();
  await page.screenshot({ path: info.outputPath("opencode-model-en.png"), animations: "disabled" });
  await page.keyboard.press("Escape");
  await expect(stage).toContainText("Test");
  await expect(button("Choose a model OpenCode")).toBeFocused();
  await expect(main.getByRole("switch", { name: "Let it work for this business" })).not.toBeChecked();
  expect(calls).toEqual([
    download,
    use,
    { op: "providers.connect", input: { id: "opencode", agreed: true, reviewed_access: warning } },
  ]);
});
