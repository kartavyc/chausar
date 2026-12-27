import { chromium } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { KEYS, expect, test } from "./fixtures";
import type { ChromeAccess, Conversation, Device, Message, Pairing } from "../../src/contracts";

const origin = "chrome-extension://dlafggcplmhdoobgmfgjbojhgldjjabj";
test("the panel only accepts one member workspace, never an owner code or an unrelated extension", async ({
  fresh: app,
}) => {
  const ws = await app.workspace("Editorial");
  const other = await app.workspace("Personal");
  const initial = (await app.call("devices.chrome_access")) as ChromeAccess;
  const access = (await app.call("devices.set_chrome_access", { ...initial, enabled: true })) as ChromeAccess;
  async function exchange(code: string, from = origin) {
    return fetch(app.url + "/api/pair", {
      method: "POST",
      headers: { Origin: from, "Content-Type": "application/json" },
      body: JSON.stringify({ code, panel_protocol: 1 }),
    });
  }
  for (const settings of [
    { role: "member", every: true },
    { role: "owner", every: true },
    { role: "member", workspaces: [ws, other] },
    { role: "viewer", workspaces: [ws] },
  ]) {
    const { code, id } = (await app.call("devices.pair_start", settings)) as Pairing;
    const response = await exchange(code);
    expect(response.ok).toBe(false);
    expect(((await app.call("devices.pairings", {})) as Pairing[]).some((p) => p.id === id)).toBe(true);
    await app.call("devices.pair_cancel", { id });
  }
  const { code } = (await app.call("devices.pair_start", {
    role: "member",
    workspaces: [ws],
    chrome_grant: access.revision,
  })) as Pairing;
  expect((await exchange(code, origin + "x")).status).toBe(403);
  const forwarded = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { Origin: origin, "Content-Type": "application/json", Via: "proxy" },
    body: JSON.stringify({ code, panel_protocol: 1 }),
  });
  expect(forwarded.status).toBe(403);
  expect((await exchange(code)).ok).toBe(true);
  const blocked = await fetch(app.url + "/api/op/devices.list", {
    method: "POST",
    headers: { Origin: origin },
  });
  expect(blocked.status).toBe(403);
});
test("download, load and use the Chrome side panel with a local test tab, then revoke it", async ({
  app,
  page,
}, info) => {
  test.setTimeout(60000);
  const ws = await app.workspace("Local pilot");
  await app.open(page, "/browser", ws);
  await page.getByRole("button", { name: "Chrome panel", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Chrome panel" });
  const access = dialog.getByRole("switch", { name: /Allow access to signed-in Chrome on this computer/ });
  await expect(access).not.toBeChecked();
  await expect(dialog.getByRole("button", { name: "Create a Chrome code" })).toHaveCount(0);
  const [download] = await Promise.all([
    page.waitForEvent("download"),
    dialog.getByRole("button", { name: "Download Chrome panel" }).click(),
  ]);
  const path = info.outputPath("panel");
  mkdirSync(path);
  execFileSync("unzip", ["-q", await download.path(), "-d", path]);
  const context = await chromium.launchPersistentContext("", {
    channel: "chromium",
    headless: true,
    viewport: { width: 380, height: 790 },
    args: [`--disable-extensions-except=${path}`, `--load-extension=${path}`],
  });
  try {
    const panel = await context.newPage();
    await panel.goto(origin + "/panel.html");
    await access.press("Space");
    await expect(access).toBeChecked();
    await dialog.getByRole("button", { name: "Create a Chrome code" }).click();
    const pass = await dialog.locator("code").innerText();
    await panel.getByText("Connection details").click();
    await panel.getByLabel("Local port").fill(new URL(app.url).port);
    await panel.getByLabel("One-time code").fill(pass);
    await panel.getByRole("button", { name: "Connect to Chausar" }).click();
    await expect(panel.locator("#workspace")).toHaveText("Local pilot");
    const site = await context.newPage();
    await site.route("**/example*", (r) =>
      r.fulfill({
        contentType: "text/html",
        body: '<article><p>Review the July outline.</p><form><input value="private"><textarea>redacted</textarea></form><p hidden>hidden draft</p><p>Another line.</p></article>',
      }),
    );
    await site.goto(app.url + "/example?secret=not-shared");
    await site.bringToFront();
    // A cached session cannot read an excerpt while the local grant is unverifiable.
    const check = app.url + "/api/op/workspaces.list";
    // The extension worker verifies the grant before it reads the active tab.
    await expect(panel.locator("#attach")).toBeEnabled();
    let blockedCheck = false;
    await context.route(check, (route) => {
      blockedCheck = true;
      return route.abort();
    });
    await panel.locator("#attach").evaluate((b: HTMLButtonElement) => b.click());
    await expect(panel.getByRole("alert")).toContainText("Cannot reach Chausar");
    await expect(panel.locator("#excerpt")).toHaveValue("");
    expect(blockedCheck).toBe(true);
    await context.unroute(check);
    await panel.locator("#attach").evaluate((b: HTMLButtonElement) => b.click());
    await expect(panel.locator("#excerpt")).toHaveValue("Review the July outline.\nAnother line.");
    await panel.locator("#excerpt").fill("Review the July outline.");
    await panel.getByLabel("Ask Chausar").fill("Check the dates.");
    await panel.screenshot({ path: info.outputPath("review.png") });
    await panel.reload();
    await expect(panel.getByLabel("Ask Chausar")).toHaveValue("Check the dates.");
    await expect(panel.getByRole("alert")).toContainText("include the page text again");
    await expect(panel.locator("#excerpt")).toHaveValue("");
    await expect(panel.getByRole("log")).not.toContainText("July outline");
    await site.bringToFront();
    await panel.locator("#attach").evaluate((b: HTMLButtonElement) => b.click());
    await expect(panel.locator("#excerpt")).toHaveValue("Review the July outline.\nAnother line.");
    await panel.locator("#excerpt").fill("Review the July outline.");
    await panel.getByRole("button", { name: "Send", exact: true }).click();
    await expect(panel.getByRole("log")).toContainText("Here is a short answer.", { timeout: 15000 });
    const rooms = (await app.call("conversations.list", {}, ws)) as Conversation[];
    const room = rooms.find((r) => r.title === "Check the dates.")!;
    const messages = (await app.call("messages.list", { conversation_id: room.id }, ws)) as Message[];
    expect(messages).toHaveLength(2);
    expect(JSON.stringify(messages)).toContain("web_excerpt");
    expect(JSON.stringify(messages)).not.toMatch(/redacted|Another line|hidden draft|not-shared/);
    await expect(dialog.getByRole("status")).toContainText("Chrome is connected to Local pilot");
    await expect(panel.getByRole("log")).not.toContainText("<outside");
    await expect(panel.locator("blockquote")).toContainText("Review the July outline.");
    await page.goto(app.url + "/chat/" + room.id);
    await expect(page.getByRole("article").filter({ hasText: "Check the dates." })).toContainText(
      "Review the July outline.",
    );
    await panel.screenshot({ path: info.outputPath("reply.png") });
    await panel.reload();
    await expect(panel.locator("#workspace")).toHaveText("Local pilot");
    const choice = panel.getByLabel("Conversation");
    const question = panel.getByLabel("Ask Chausar");
    await expect(choice).toHaveValue(room.id);
    await expect(question).toHaveValue("");
    await question.fill("Keep this in July");
    await choice.selectOption("");
    await expect(question).toHaveValue("");
    await question.fill("New project");
    await choice.selectOption(room.id);
    await expect(question).toHaveValue("Keep this in July");
    await panel.reload();
    await expect(question).toHaveValue("Keep this in July");
    await expect(panel.getByRole("log")).toContainText("Check the dates.");
    const devices = (await app.call("devices.list", {})) as Device[];
    const joined = devices.find((d) => d.platform === "Chrome panel" && !d.revoked_at)!;
    expect(joined.role).toBe("member");
    await app.open(page, "/browser", ws);
    await page.getByRole("button", { name: "Chrome panel", exact: true }).click();
    await expect(access).toBeChecked();
    await access.click();
    await expect(access).not.toBeChecked();
    await expect(panel.getByLabel("One-time code")).toBeVisible({ timeout: 8000 });
    await expect(panel.locator("body")).not.toContainText("Check the dates.");
    await expect(site.getByText("Review the July outline.")).toBeVisible();
    expect(
      ((await app.call("devices.list")) as Device[]).find((d) => d.id === joined.id)?.revoked_at,
    ).toBeTruthy();
    await access.click();
    await dialog.getByRole("button", { name: "Create a Chrome code" }).click();
    await panel.getByLabel("One-time code").fill(await dialog.locator("code").innerText());
    await panel.getByRole("button", { name: "Connect to Chausar" }).click();
    await expect(panel.locator("#workspace")).toHaveText("Local pilot");
    await expect(question).toHaveValue("");
    await choice.selectOption(room.id);
    await expect(question).toHaveValue("");
    await panel.getByRole("button", { name: "Sign out" }).click();
    await expect
      .poll(async () =>
        ((await app.call("devices.list", {})) as Device[]).some(
          (d) => d.platform === "Chrome panel" && !d.revoked_at,
        ),
      )
      .toBe(false);
    await panel.reload();
    await expect(panel.getByLabel("One-time code")).toBeVisible();
  } finally {
    await context.close();
  }
});

test("the host can disable Chrome by keyboard in Hindi without affecting isolated profiles", async ({
  fresh: app,
  page,
}) => {
  await app.call("providers.connect", { id: "openai", base_url: app.ai.url, key: KEYS.good });
  const ws = await app.workspace("Local studio");
  await app.call("browser.profile_create", { name: "Separate desk" }, ws);
  const profiles = await app.call("browser.profiles", {}, ws);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/browser", ws);
  await page.getByRole("button", { name: "Chrome पैनल", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Chrome पैनल" });
  const access = dialog.getByRole("switch", { name: /इस कंप्यूटर पर साइन इन किए हुए Chrome तक पहुँच दें/ });
  await expect(access).not.toBeChecked();
  await access.press("Space");
  await dialog.getByRole("button", { name: "Chrome कोड बनाएँ" }).click();
  await expect(dialog.locator("code")).toBeVisible();
  await access.press("Space");
  await expect(access).not.toBeChecked();
  await expect(dialog.locator("code")).toHaveCount(0);
  expect(await app.call("devices.pairings")).toEqual([]);
  expect(await app.call("browser.profiles", {}, ws)).toEqual(profiles);
});
