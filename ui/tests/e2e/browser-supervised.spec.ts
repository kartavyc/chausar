import type { Agent, Pairing, SupervisedBrowserProfile } from "../../src/contracts";
import { expect, test } from "./fixtures";

const profilesPage = "/browser?view=profiles";
const sectionName = "Supervised site sharing";
const profileName = "Catalogue review";
const origin = "https://catalogue.test:8443";

test.skip(process.platform === "win32", "Supervised site sharing requires a Unix engine.");

test("the host owner can create a profile, assign one exact origin and revoke it after a reload", async ({
  app,
  page,
}) => {
  test.setTimeout(60_000);
  const workspace = await app.workspace("Catalogue studio");
  const reader = (await app.call("agents.create", { name: "Catalogue Reader" }, workspace)) as Agent;
  const editor = (await app.call("agents.create", { name: "Catalogue Editor" }, workspace)) as Agent;
  await app.open(page, profilesPage, workspace);

  const sharing = page.getByRole("region", { name: sectionName, exact: true });
  const name = sharing.getByRole("textbox", { name: "Supervised profile name" });
  const make = sharing.getByRole("button", { name: "Make profile", exact: true });
  await expect(sharing.getByText("No supervised profiles yet.")).toBeVisible();
  await name.fill("   ");
  await expect(make).toBeDisabled();
  await name.fill(profileName);
  await make.click();

  const profilePicker = sharing.getByRole("combobox", { name: "Supervised browser profile" });
  const profile = sharing.getByRole("region", { name: profileName, exact: true });
  const noAssignments = profile.getByText("No site assignments.", { exact: true });
  await expect(profilePicker).toHaveText(profileName);
  await expect(noAssignments).toBeVisible();
  const profiles = () => app.call("browser.supervised_profiles", {}, workspace);
  const [saved] = (await profiles()) as SupervisedBrowserProfile[];
  if (!saved) throw new Error("The engine did not save the supervised profile.");
  expect(saved).toMatchObject({ name: profileName, open: false });
  const assignments = () => app.call("browser.supervised_assignments", { profile: saved.id }, workspace);

  const address = profile.getByRole("textbox", { name: "Exact HTTPS origin" });
  const assign = profile.getByRole("button", { name: "Assign site", exact: true });
  const open = profile.getByRole("button", { name: "Open site in managed browser" });
  await address.fill(origin);
  await expect(assign).toBeDisabled();
  await expect(open).toBeDisabled();
  await profile.getByRole("combobox", { name: "Assign to agent" }).click();
  await expect(page.getByRole("option", { name: editor.name, exact: true })).toBeVisible();
  await page.getByRole("option", { name: reader.name, exact: true }).click();
  await address.clear();
  await expect(assign).toBeDisabled();

  const invalid = page.locator(".toasts").getByRole("listitem").filter({
    hasText: "Enter an exact HTTPS origin, including the port if needed.",
  });
  for (const addressText of ["http://catalogue.test:8443", `${origin}/items`, "https://*.catalogue.test"]) {
    await address.fill(addressText);
    await assign.click();
    await expect(invalid).toBeVisible();
    await expect(noAssignments).toBeVisible();
    expect(await assignments()).toEqual([]);
    await invalid.getByRole("button", { name: "Dismiss", exact: true }).click();
    await expect(invalid).toHaveCount(0);
  }

  await address.fill("https://CATALOGUE.test:8443/");
  await assign.click();
  const assignment = profile.getByRole("listitem").getByText(`${origin} · ${reader.name}`, { exact: true });
  const revoke = profile.getByRole("button", { name: `Revoke ${origin} for ${reader.name}`, exact: true });
  await expect(assignment).toBeVisible();
  await expect(open).toBeEnabled();
  expect(await assignments()).toMatchObject([{ origin, agent_id: reader.id }]);

  await page.reload();
  await profilePicker.click();
  await page.getByRole("option", { name: profileName, exact: true }).click();
  await expect(assignment).toBeVisible();
  await revoke.click();
  await expect(noAssignments).toBeVisible();
  await expect(revoke).toHaveCount(0);
  await expect(open).toBeDisabled();
  expect(await assignments()).toEqual([]);
  expect(await profiles()).toEqual([saved]);

  await page.reload();
  await profilePicker.click();
  await page.getByRole("option", { name: profileName, exact: true }).click();
  await expect(noAssignments).toBeVisible();
});

for (const role of ["member", "owner"] as const) {
  test(`a paired ${role} cannot view or manage supervised profiles`, async ({ app, page }) => {
    const workspaceName = `Catalogue pairing for ${role}`;
    const workspace = await app.workspace(workspaceName);
    const saved = (await app.call(
      "browser.supervised_create",
      { name: profileName },
      workspace,
    )) as SupervisedBrowserProfile;
    const invitation = (await app.call("devices.pair_start", {
      name: `Catalogue tablet (${role})`,
      role,
      origin: app.url,
      workspaces: [workspace],
    })) as Pairing;

    if (!invitation.url) throw new Error("The engine did not return an invitation link.");
    await page.goto(invitation.url);
    // The app navigates immediately after pairing. Keep the local API response
    // available for denial checks even after the initial document is gone.
    let token: string | undefined;
    await page.route(`${app.url}/api/pair`, async (route) => {
      const response = await route.fetch();
      const { ok } = (await response.json()) as { ok?: { token: string } };
      token = ok?.token;
      await route.fulfill({ response });
    });
    await page.getByRole("button", { name: "Join server", exact: true }).click();
    await expect.poll(() => Boolean(token)).toBe(true);
    const call = (op: string, input = {}) =>
      fetch(`${app.url}/api/op/${op}`, {
        method: "POST",
        headers: {
          authorization: `Bearer ${token}`,
          "content-type": "application/json",
          "x-chausar-workspace": workspace,
        },
        body: JSON.stringify(input),
      });
    const identity = await call("people.me");
    expect(identity.ok).toBe(true);
    const me = (await identity.json()).ok;
    expect(me).toMatchObject({ role });
    expect(me.host_owner ?? false).toBe(false);

    const picker = page.getByRole("button", { name: /^Workspace: / });
    await picker.click();
    await page.getByRole("menuitemcheckbox", { name: workspaceName, exact: true }).click();
    await expect(picker).toHaveAccessibleName(`Workspace: ${workspaceName}`);
    await page.goto(app.url + profilesPage);
    if (role === "owner") {
      await expect(page.getByRole("region", { name: "Browser profiles", exact: true })).toBeVisible();
    } else {
      await expect(page.getByText("Only the owner can view browser sessions", { exact: true })).toBeVisible();
    }
    await expect(page.getByRole("region", { name: sectionName, exact: true })).toHaveCount(0);

    for (const [op, input] of [
      ["browser.supervised_profiles", {}],
      ["browser.supervised_assignments", { profile: saved.id }],
      ["browser.supervised_create", { name: "Another catalogue profile" }],
    ] as const) {
      const response = await call(op, input);
      expect(response.status, op).toBe(403);
      expect(await response.json(), op).toMatchObject({ error: { code: "denied" } });
    }
    expect(await app.call("browser.supervised_profiles", {}, workspace)).toEqual([saved]);
  });
}
