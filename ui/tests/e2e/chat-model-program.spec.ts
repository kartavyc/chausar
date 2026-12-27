import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import type { Conversation, Provider } from "../../src/contracts";
import { startEngine } from "./engine";
import { KEYS, StandInAi } from "./ai";
import { testPort } from "./loopback";

const ui = process.env.CHAUSAR_UI ?? new URL("../../dist", import.meta.url).pathname;

test("a targeted chat check finds a new program and a version change without connecting or sending", async ({
  page,
}, info) => {
  test.skip(process.platform === "win32", "Uses Unix stand-ins");
  const bare = mkdtempSync(join(tmpdir(), "chausar-check-"));
  const log = join(bare, "starts");
  const program = (name: string, script: string) =>
    writeFileSync(join(bare, name), `#!/bin/sh\necho "$@" >> "${log}"\n${script}\n`, { mode: 0o755 });
  const version = (v: string) =>
    program(
      "claude",
      `case "$*" in
    --version) echo "${v}" ;;
    "auth status") echo '{"loggedIn":false}' ;;
    *) exit 1 ;;
  esac`,
    );
  version("1.0.0");
  const ai = new StandInAi(testPort(90 + info.workerIndex));
  await ai.start();
  const app = await startEngine(testPort(60 + info.workerIndex), {
    ui,
    env: { HOME: bare, PATH: bare + ":/usr/bin:/bin" },
  });
  try {
    const { id: ws } = (await app.call("workspaces.create", { name: "Studio", kind: "business" })) as {
      id: string;
    };
    await app.call("providers.connect", { id: "openai", base_url: ai.url, key: KEYS.good }, ws);
    const { id } = (await app.call("conversations.create", {}, ws)) as Conversation;
    const provider = async (name: string) =>
      ((await app.call("providers.list", {}, ws)) as Provider[]).find((p) => p.id === name)!;
    await page.addInitScript(
      ([host, w]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: w })),
      [new URL(app.url).host, ws] as const,
    );
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(app.url + "/#token=" + app.token);
    await expect(page.locator("main").first()).toBeVisible();
    await page.goto(app.url + "/chat/" + id);
    const draft = page.locator("textarea[data-message]").first();
    await draft.fill("Keep this question unsent");
    const checks: string[] = [];
    await page.routeWebSocket("**/rpc", (socket) => {
      const host = socket.connectToServer();
      socket.onMessage((message) => {
        const frame = JSON.parse(String(message));
        if (frame.op === "providers.detect") {
          checks.push(frame.input.id);
          if (checks.length === 1) {
            socket.send(
              JSON.stringify({ id: frame.id, error: { code: "unavailable", message: "Check interrupted." } }),
            );
            return;
          }
        }
        host.send(message);
      });
    });
    await page.reload();
    await expect(draft).toHaveValue("Keep this question unsent");
    ai.asked = [];
    await page.getByRole("button", { name: /AI for this chat$/ }).click();
    const dialog = page.getByRole("dialog", { name: "AI for this chat" });
    await dialog.getByRole("button", { name: "Check an installed AI" }).click();
    const select = async (name: string) => {
      await dialog.getByRole("combobox", { name: "AI program" }).click();
      await page.getByRole("option", { name, exact: true }).click();
    };
    await select("Hermes");
    const check = dialog.getByRole("button", { name: "Check again", exact: true });
    expect(checks).toEqual([]);
    await check.click();
    await expect(dialog).toContainText("Check interrupted.");
    await check.click();
    await expect(dialog).toContainText("Hermes is not installed");
    program("hermes", "exit 1");
    await check.click();
    await expect(dialog).toContainText("Hermes is on this computer");
    expect((await provider("hermes")).connected).toBe(false);
    await select("Claude Code");
    await check.click();
    await expect(dialog).toContainText("too old");
    version("2.1.300");
    await check.click();
    await expect(dialog).toContainText("2.1.300");
    await expect(dialog).toContainText("not signed in");
    expect((await provider("claude")).connected).toBe(false);
    expect(checks).toEqual(["hermes", "hermes", "hermes", "claude", "claude"]);
    expect(existsSync(log)).toBe(true);
    expect(
      readFileSync(log, "utf8")
        .trim()
        .split("\n")
        .every((args) => args === "--version" || args === "auth status"),
    ).toBe(true);
    expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.screenshot({ path: info.outputPath("check-one.png") });
    await page.keyboard.press("Escape");
    await expect(draft).toHaveValue("Keep this question unsent");
    expect(((await app.call("conversations.get", { id }, ws)) as Conversation).choice ?? null).toBeNull();
    expect(await app.call("runs.list", { conversation_id: id }, ws)).toEqual([]);
    expect(ai.asked).toHaveLength(0);
  } finally {
    app.stop();
    await ai.stop();
    rmSync(bare, { recursive: true, force: true });
  }
});
