import { openSidebarTools } from "./sidebar-tools";
import type { Pairing, Workspace } from "../../src/contracts";
import { KEYS, type Stage, expect, test } from "./fixtures";
import { desktopComputers, linkComputer } from "./computers";
import { pairMember } from "./pair-member";
import { caller } from "./seed";

async function pairOwner(engine: Stage) {
  const { code } = (await engine.call("devices.pair_start", { role: "owner", every: true })) as Pairing;
  const response = await fetch(engine.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name: "Design desktop" }),
  });
  expect(response.ok).toBe(true);
  const { ok } = (await response.json()) as { ok: { token: string } };
  const id = new URL(engine.url).host;
  return { id, name: id, url: engine.url, token: ok.token };
}

const names = async (list: Promise<unknown>) => ((await list) as Workspace[]).map((w) => w.name);

test("a paired owner creates on the selected computer and reopens the same workspace after restart", async ({
  app,
  fresh,
  second,
  page,
}, info) => {
  test.setTimeout(60_000);
  const here = await app.workspace("Design room");
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const shared = await fresh.workspace("Remote studio");
  const member = await pairMember(fresh, shared);
  const sharedAgents = await member.call("agents.list", {}, shared);
  // A matching name on the first computer must not satisfy the check on the selected one.
  await second.workspace("Banyan Books");
  const other = await pairOwner(second);
  const chosen = await pairOwner(fresh);
  const owner = caller(chosen.url, chosen.token);
  const list = (call: Stage["call"]) => call("workspaces.list") as Promise<Workspace[]>;
  const localBefore = await list(app.call);
  const otherBefore = await list(second.call);
  const before = await list(owner);
  await desktopComputers(page, app, here, [other, chosen]);
  await page.goto("http://tauri.localhost/");
  await page.getByRole("button", { name: /^Workspace: (?:.+ · )?Design room$/ }).click();
  await page.getByRole("menuitem", { name: "New workspace on another computer" }).click();
  const dialog = page.getByRole("dialog", { name: "New workspace on another computer" });
  const computer = dialog.getByRole("combobox", { name: "Computer" });
  await expect(computer).toContainText("Choose a computer");
  await computer.click();
  await page.getByRole("option", { name: chosen.id, exact: true }).click();
  await expect(computer).toContainText(chosen.id);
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
  await expect(
    page
      .getByRole("navigation", { name: "Computers", exact: true })
      .getByRole("button", { name: chosen.id, exact: true }),
  ).toHaveAttribute("aria-pressed", "true");
  const after = await list(owner);
  const added = after.filter((w) => !before.some((old) => old.id === w.id));
  expect(added).toMatchObject([{ name: "Banyan Books", state: "active", kind: "business" }]);
  const id = added[0]!.id;
  expect(after).toEqual([...before, added[0]]);
  await owner("agents.create", { name: "Banyan editor", role: "Checks proofs" }, id);

  // Close the only page with seeded connections. The new one must use the saved pairings.
  const context = page.context();
  await page.close();
  await Promise.all([app.kill(), fresh.kill(), second.kill()]);
  await Promise.all([app.restart(), fresh.restart(), second.restart()]);
  expect(await list(app.call)).toEqual(localBefore);
  expect(await list(second.call)).toEqual(otherBefore);
  expect(await list(owner)).toEqual(after);
  expect(await list(member.call)).toMatchObject([{ id: shared }]);
  expect(await member.call("agents.list", {}, shared)).toEqual(sharedAgents);
  await expect(member.call("agents.list", {}, id)).rejects.toThrow("That is not in this workspace.");
  await expect(member.call("workspaces.create", { name: "Blocked", kind: "business" })).rejects.toThrow(
    "Only the owner can use this.",
  );
  expect(await list(fresh.call)).toEqual(after);

  const reopened = await context.newPage();
  await reopened.goto("http://tauri.localhost/");
  await expect(reopened.getByRole("button", { name: "Workspace: Design room" })).toBeVisible();
  const rail = reopened.getByRole("navigation", { name: "Computers", exact: true });
  const target = rail.getByRole("button", { name: chosen.id, exact: true });
  await target.click();
  await expect(target).toHaveAttribute("aria-pressed", "true");
  await reopened.getByRole("button", { name: /^Workspace: / }).click();
  await reopened.getByRole("menuitemcheckbox", { name: "Banyan Books", exact: true }).click();
  await expect(reopened.getByRole("button", { name: "Workspace: Banyan Books" })).toBeVisible();
  await openSidebarTools(reopened);
  await reopened.getByRole("link", { name: "Agents", exact: true }).click();
  await expect(reopened.getByRole("link", { name: /Banyan editor.*Checks proofs/ })).toBeVisible();
  await expect(target).toHaveAttribute("aria-pressed", "true");
  await reopened.screenshot({ path: info.outputPath("reopened.png") });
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
