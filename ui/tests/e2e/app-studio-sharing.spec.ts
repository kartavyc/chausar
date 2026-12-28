/**
 * Sharing a saved App Studio app, against the real engine on a throwaway home. The link is a
 * loopback address read by this test, so nothing is published beyond this computer.
 */
import type { Page } from "@playwright/test";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import type { Dashboard } from "../../src/contracts";
import { expect, test } from "./fixtures";

const WEEK = 7 * 24 * 60 * 60 * 1000;
// Typed into the app but never part of what it shows.
const SAVED_INPUT = "Meera fictional gate note";
const PREVIEW_INPUT = "Devika fictional side door";
const PRIVATE = new RegExp(`${SAVED_INPUT}|${PREVIEW_INPUT}|Cardamom|customer_note|Clear packed items`);

const file = "App Studio/nilgiri-counter/app.json";
type Saved = { file: { version: number }; text: string };
type Blueprint = { title: string; initialState: Record<string, unknown> };

// Makes a new link from the panel and returns the only copy of its address and passcode.
async function makeLink(page: Page, version: number) {
  await page.getByRole("button", { name: `Save and review version ${version}` }).click();
  const review = page.getByRole("dialog", { name: "Share a read-only snapshot" });
  await review.getByRole("checkbox", { name: /I reviewed this page for private information/ }).click();
  await review.getByRole("button", { name: "Make a link" }).click();
  const ready = page.getByRole("dialog", { name: "Private link ready" });
  const url = await ready.getByRole("textbox", { name: "Link", exact: true }).inputValue();
  const passcode = await ready.getByRole("textbox", { name: "Passcode", exact: true }).inputValue();
  await ready.getByRole("button", { name: "Done" }).click();
  await expect(ready).toHaveCount(0);
  return { url, passcode };
}

test("shares only reviewed saved values behind a passcode, and updates, stops and expires", async ({
  app,
  page,
}) => {
  test.setTimeout(60_000);
  const ws = await app.workspace("Fictional Nilgiri Studio");
  const externalUrls: string[] = [];
  page.on("request", (request) => {
    const url = request.url();
    if (/^https?:\/\//.test(url) && !url.startsWith(app.url + "/")) externalUrls.push(url);
  });
  // Only the pages App Studio made: a workspace may hold others.
  const boards = async () =>
    ((await app.call("dashboards.list", {}, ws)) as Dashboard[]).filter((d) =>
      d.pages.some((p) => p.id?.startsWith("app_studio_")),
    );
  const saved = async () => (await app.call("files.read", { path: file }, ws)) as Saved;
  const edit = async (change: (blueprint: Blueprint) => void) => {
    const now = await saved();
    const blueprint = JSON.parse(now.text) as Blueprint;
    change(blueprint);
    await app.call(
      "files.write",
      { path: file, text: JSON.stringify(blueprint, null, 2) + "\n", expect_version: now.file.version },
      ws,
    );
  };

  await app.open(page, "/app-studio", ws);
  await page.getByRole("button", { name: "New app project" }).first().click();
  await page.getByLabel("Project name").fill("Nilgiri Counter");
  await page.getByRole("button", { name: "Create project" }).click();
  await expect(page.getByRole("heading", { name: "Nilgiri Counter", level: 1 })).toBeVisible();

  // Version 2 keeps a filled-in input and hides the packed row. The preview then gets an unsaved row.
  await edit((blueprint) => {
    blueprint.initialState.customer_note = SAVED_INPUT;
    blueprint.initialState.filter = "open";
  });
  await page.reload();
  await expect(page.getByText("Version 2", { exact: true })).toBeVisible();
  await page.getByLabel("Add item to pack").fill(PREVIEW_INPUT);
  await page.getByRole("button", { name: "Add item" }).click();
  await expect(page.getByText(PREVIEW_INPUT)).toBeVisible();

  const shareTab = page.getByRole("radio", { name: "Share app" });
  await shareTab.click();
  await expect(page.getByText("No active snapshot link")).toBeVisible();
  await expect(page.getByText("This link works only on this computer.")).toBeVisible();
  await page.getByText("What the workspace dashboard will contain").click();
  const contents = page.locator("details").filter({ hasText: "What the workspace dashboard will contain" });
  await expect(contents).toContainText("Assam loose leaf 500g");
  await expect(contents).not.toContainText(PRIVATE);
  // Looking at the panel saves nothing.
  expect(await boards()).toEqual([]);

  await page.getByRole("button", { name: "Save and review version 2" }).click();
  const review = page.getByRole("dialog", { name: "Share a read-only snapshot" });
  const reviewed = review.frameLocator("iframe").locator("body");
  await expect(reviewed).toContainText("Assam loose leaf 500g");
  await expect(reviewed).not.toContainText(PRIVATE);
  const make = review.getByRole("button", { name: "Make a link" });
  await expect(make).toBeDisabled();
  const [draft, ...others] = await boards();
  expect(others).toEqual([]);
  expect(draft!.published).toBe(false);
  expect(draft!.pages[0]!.widgets!.every((w) => w.kind === "text" && w.query == null)).toBe(true);
  expect(JSON.stringify(draft)).not.toMatch(PRIVATE);
  await review.getByRole("button", { name: "Cancel" }).click();
  await expect(review).toHaveCount(0);

  const before = Date.now();
  const first = await makeLink(page, 2);
  expect(first.url.startsWith(app.url + "/p/")).toBe(true);
  expect(first.url.slice(app.url.length)).toMatch(/^\/p\/[0-9a-f]{64}$/);
  const until = (await boards())[0]!.protected_until!;
  expect(until).toBeGreaterThanOrEqual(before + WEEK);
  expect(until).toBeLessThanOrEqual(Date.now() + WEEK);

  const read = (link: typeof first, passcode = link.passcode) =>
    page.request.post(link.url, { form: { passcode } });
  const opened = await read(first);
  expect(opened.status()).toBe(200);
  expect(opened.headers()["cache-control"]).toBe("no-store");
  const shared = await opened.text();
  expect(shared).toContain("Assam loose leaf 500g");
  expect(shared).toContain("Nilgiri Counter");
  expect(shared).not.toMatch(PRIVATE);
  // Neither the bare address nor a passcode in it opens the page.
  for (const url of [first.url, `${first.url}?passcode=${first.passcode}`]) {
    expect(await (await page.request.get(url)).text()).not.toContain("Assam");
  }
  const refused = await read(first, "wrong");
  expect(refused.status()).toBe(403);
  expect(await refused.text()).not.toContain("Assam");

  // The one-time passcode and link are not kept by the app.
  await page.reload();
  await shareTab.click();
  await expect(page.getByText("The shared copy matches the saved app.")).toBeVisible();
  const kept = await page.evaluate(() => JSON.stringify([{ ...localStorage }, { ...sessionStorage }]));
  expect(kept).not.toContain(first.passcode);
  expect(kept).not.toContain(first.url.slice(app.url.length));
  await expect(page.getByRole("textbox", { name: "Passcode", exact: true })).toHaveCount(0);

  // Saving a new version does not change what readers see, and neither does a cancelled update.
  await page.getByRole("radio", { name: "Edit" }).click();
  await page.getByLabel("App title").fill("Nilgiri Winter Desk");
  await page.getByRole("button", { name: "Save version" }).click();
  await expect(page.getByText("Version 3", { exact: true })).toBeVisible();
  await shareTab.click();
  const behind = page.getByText("Readers still see version 2. The saved app has changed.");
  await expect(behind).toBeVisible();
  const again = page.getByRole("button", { name: "Save and review version 3" });
  await again.click();
  const replace = page.getByRole("dialog", { name: "Replace the copy at the same link?" });
  const next = replace.frameLocator("iframe").locator("body");
  const update = replace.getByRole("button", { name: "Update shared copy" });
  const confirmed = replace.getByRole("checkbox", { name: /I reviewed this page for private information/ });
  await expect(next).toContainText("Nilgiri Winter Desk");
  await expect(update).toBeDisabled();
  await replace.getByRole("button", { name: "Cancel" }).click();
  await expect(behind).toBeVisible();
  expect(await (await read(first)).text()).not.toContain("Winter Desk");

  // An edit made elsewhere during a review blocks that review.
  await again.click();
  await confirmed.click();
  await expect(update).toBeEnabled();
  await edit((blueprint) => {
    blueprint.title = "Nilgiri Harvest Desk";
  });
  await expect(replace.getByRole("alert")).toContainText("The app or its link changed");
  await expect(update).toBeDisabled();
  expect(await (await read(first)).text()).not.toContain("Winter Desk");
  await replace.getByRole("button", { name: "Cancel" }).click();
  await page.getByRole("button", { name: "Reload latest" }).click();

  await page.getByRole("button", { name: "Save and review version 4" }).click();
  await expect(next).toContainText("Nilgiri Harvest Desk");
  await expect(next).not.toContainText(PRIVATE);
  await confirmed.click();
  await update.click();
  await expect(page.getByText("The shared copy matches the saved app.")).toBeVisible();
  const updated = await (await read(first)).text();
  expect(updated).toContain("Nilgiri Harvest Desk");
  expect(updated).not.toContain("Winter Desk");
  expect(updated).not.toMatch(PRIVATE);
  expect(await boards()).toHaveLength(1);
  expect((await boards())[0]!.protected_until).toBe(until);

  await page.getByRole("button", { name: "Stop sharing" }).click();
  await page
    .getByRole("dialog", { name: "Stop sharing this app snapshot?" })
    .getByRole("button", { name: "Stop sharing" })
    .click();
  await expect(page.getByText("No active snapshot link")).toBeVisible();
  expect((await read(first)).status()).toBe(404);
  expect((await page.request.get(first.url)).status()).toBe(404);

  // A new link does not revive the old one, and stops working when its time is up.
  const second = await makeLink(page, 4);
  expect(second.url).not.toBe(first.url);
  expect((await read(second, first.passcode)).status()).toBe(403);
  expect((await read(second)).status()).toBe(200);
  expect((await read(first)).status()).toBe(404);
  const db = new DatabaseSync(join(app.home, "chausar.sqlite"));
  try {
    db.exec("PRAGMA busy_timeout = 4000");
    const expired = db
      .prepare("UPDATE dashboard_shares SET expires_at = ? WHERE dashboard_id = ? AND revoked_at IS NULL")
      .run(Date.now() - 1000, (await boards())[0]!.id);
    expect(expired.changes).toBe(1);
  } finally {
    db.close();
  }
  const late = await read(second);
  expect(late.status()).toBe(404);
  expect(await late.text()).not.toContain("Assam");
  await page.reload();
  await shareTab.click();
  await expect(page.getByText("No active snapshot link")).toBeVisible();

  expect(externalUrls).toEqual([]);
});
