import type { Workspace } from "../../src/contracts";
import { KEYS, expect, test } from "./fixtures";
import { desktopComputers, linkComputer } from "./computers";

const names = async (list: Promise<unknown>) => ((await list) as Workspace[]).map((w) => w.name);

test("the owner adds a workspace on another known computer without switching first", async ({
  app,
  fresh,
  page,
}, info) => {
  test.setTimeout(60_000);
  const here = await app.workspace("Design room");
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  await fresh.workspace("Remote studio");
  const host = new URL(fresh.url).host;
  await desktopComputers(page, app, here, [{ id: host, name: host, url: fresh.url, token: fresh.token }]);
  await page.goto("http://tauri.localhost/");
  await page.getByRole("button", { name: /^Workspace: (?:.+ · )?Design room$/ }).click();
  await page.getByRole("menuitem", { name: "New workspace on another computer" }).click();
  const dialog = page.getByRole("dialog", { name: "New workspace on another computer" });
  await expect(dialog.getByRole("combobox", { name: "Computer" })).toContainText(host);
  await dialog.getByLabel("Name", { exact: true }).fill("Banyan Books");

  // A computer that stops answering offers nothing, then recovers in place.
  await fresh.kill();
  await expect(dialog.getByRole("alert")).toContainText("cannot be reached");
  await expect(dialog.getByRole("button", { name: "Create", exact: true })).toBeDisabled();
  // It reconnects by itself, so "Try again" may be gone before anybody could press it.
  await fresh.restart();
  await expect(dialog.getByLabel("Name", { exact: true })).toHaveValue("Banyan Books", { timeout: 20_000 });
  await page.screenshot({ path: info.outputPath("elsewhere.png") });

  await dialog.getByRole("button", { name: "Create", exact: true }).click();
  await expect(page.getByRole("button", { name: "Workspace: Banyan Books" })).toBeVisible();
  await expect(dialog).toHaveCount(0);
  expect((await names(fresh.call("workspaces.list", {}))).filter((n) => n === "Banyan Books")).toHaveLength(
    1,
  );
  expect(await names(app.call("workspaces.list", {}))).not.toContain("Banyan Books");
});

test("a member of another computer cannot create there, in Hindi", async ({ app, fresh, page }) => {
  const here = await app.workspace("Design room");
  const shared = await fresh.workspace("Shared studio");
  const link = await linkComputer(fresh, shared, "member");
  const before = await names(fresh.call("workspaces.list", {}));
  await desktopComputers(page, app, here, [link]);
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.goto("http://tauri.localhost/");
  await page.getByRole("button", { name: /^कार्यक्षेत्र: (?:.+ · )?Design room$/ }).click();
  await page.getByRole("menuitem", { name: "दूसरे कंप्यूटर पर नया कार्यक्षेत्र" }).click();
  const dialog = page.getByRole("dialog", { name: "दूसरे कंप्यूटर पर नया कार्यक्षेत्र" });
  await expect(dialog.getByRole("alert")).toContainText("कार्यक्षेत्र नहीं बना सकता");
  await expect(dialog.getByRole("button", { name: "बनाएँ", exact: true })).toBeDisabled();
  await expect(dialog.getByRole("textbox")).toHaveCount(0);
  expect(await names(fresh.call("workspaces.list", {}))).toEqual(before);
});
