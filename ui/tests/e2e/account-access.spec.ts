import type { Page } from "@playwright/test";
import type { Pairing } from "../../src/contracts";
import { expect, test, KEYS, type Stage } from "./fixtures";
import { caller } from "./seed";

// Let Playwright intercept the simulated outage even if the app has just installed its worker.
test.use({ serviceWorkers: "block" });

async function join(fresh: Stage, name: string, role: "member" | "viewer", workspaces: string[]) {
  const { code } = (await fresh.call("devices.pair_start", { name, role, workspaces })) as Pairing;
  const r = await fetch(fresh.url + "/api/pair", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ code }),
  });
  expect(r.ok).toBe(true);
  const body = (await r.json()) as { ok: { device_id: string; token: string } };
  return body.ok;
}
async function confirmSignOut(page: Page) {
  await page.getByRole("button", { name: "Sign out", exact: true }).click();
  await page
    .getByRole("dialog", { name: "Sign out of this device?" })
    .getByRole("button", { name: "Sign out" })
    .click();
}

test("a member can check access and sign out all their tabs without touching another login", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  await fresh.workspace("Owners only");
  const shared = await fresh.workspace("Team projects");
  const personal = await fresh.workspace("Personal notes");
  const mina = await join(fresh, "Mina", "member", [shared, personal]);
  const hari = await join(fresh, "Hari", "viewer", [shared]);
  await page.setViewportSize({ width: 390, height: 844 });
  await page.goto(fresh.url + "/settings/this-device#token=" + mina.token);
  await expect(page.getByText("Mina · Member")).toBeVisible();
  const rooms = page.getByRole("list", { name: "Your workspaces" });
  await expect(rooms.getByRole("listitem")).toHaveCount(2);
  await expect(page.locator("body")).not.toContainText("Owners only");
  if (await rooms.getByRole("button", { name: "Team projects" }).count()) {
    await rooms.getByRole("button", { name: "Team projects" }).click();
  }
  await expect(page.getByText("Who else can see Team projects?")).toBeVisible();
  const other = page.getByRole("list", { name: "Other devices with access" });
  await expect(other).toContainText("Hari");
  await expect(other).toContainText("Viewer");
  await rooms.getByRole("button", { name: "Personal notes" }).click();
  await expect(page.getByText("No other members or viewers here.")).toBeVisible();
  await expect(page.locator("body")).not.toContainText("Hari");
  const tab = await page.context().newPage();
  await tab.goto(fresh.url + "/settings/this-device");
  await expect(tab.getByText("Mina · Member")).toBeVisible();
  await page.getByRole("button", { name: "Sign out" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
  await expect(caller(fresh.url, mina.token)("people.me")).resolves.toMatchObject({ role: "member" });
  await confirmSignOut(page);
  for (const p of [page, tab]) {
    await expect(p.getByRole("heading", { name: "Connect this device" })).toBeVisible();
    await expect(p.locator("body")).not.toContainText("Personal notes");
    expect(await p.evaluate((token) => JSON.stringify(localStorage).includes(token), mina.token)).toBe(false);
  }
  await expect(caller(fresh.url, mina.token)("people.me")).rejects.toThrow();
  await expect(caller(fresh.url, hari.token)("people.me")).resolves.toMatchObject({ role: "viewer" });
});

test("a viewer can still sign out when the last shared workspace has been archived", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const room = await fresh.workspace("Temporary work");
  const viewer = await join(fresh, "Leila", "viewer", [room]);
  await fresh.call("workspaces.archive", { id: room });
  await page.goto(fresh.url + "/#token=" + viewer.token);
  await expect(page.getByRole("heading", { name: "No workspaces available" })).toBeVisible();
  await confirmSignOut(page);
  await expect(page.getByRole("heading", { name: "Connect this device" })).toBeVisible();
  await expect(caller(fresh.url, viewer.token)("people.me")).rejects.toThrow();
});

test("a failed revocation is visible and can be retried without silently losing access", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const room = await fresh.workspace("Temporary work");
  const viewer = await join(fresh, "Leila", "viewer", [room]);
  await page.goto(fresh.url + "/settings/this-device#token=" + viewer.token);
  await page.route("**/api/op/devices.sign_out", (route) => route.abort(), { times: 1 });
  await confirmSignOut(page);
  await expect(page.getByText("Sign-out was not confirmed.", { exact: false })).toBeVisible();
  await expect(page.getByRole("button", { name: "Forget login" })).toBeVisible();
  await expect(caller(fresh.url, viewer.token)("people.me")).resolves.toMatchObject({ role: "viewer" });
  await confirmSignOut(page);
  await expect(page.getByRole("heading", { name: "Connect this device" })).toBeVisible();
  await expect(caller(fresh.url, viewer.token)("people.me")).rejects.toThrow();
});

test("a different code joining does not complete this invitation, and remote cancellation hides the code", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const room = await fresh.workspace("Workspace");
  await fresh.open(page, "/settings/devices", room);
  await page.getByRole("button", { name: "Add a device" }).click();
  const dialog = page.getByRole("dialog", { name: "Add a device" });
  await dialog.getByRole("button", { name: "Make a code" }).click();
  const code = dialog.locator("p.font-mono");
  await expect(code).toBeVisible();
  const first = await code.innerText();
  const [pending] = (await fresh.call("devices.pairings", {})) as { id: string }[];
  await join(fresh, "Unrelated device", "member", [room]);
  await expect(page.locator("main")).toContainText("Unrelated device");
  await expect(code).toHaveText(first);
  await fresh.call("devices.pair_cancel", { id: pending!.id });
  await expect(dialog.getByText("This code is no longer active.")).toBeVisible();
  await expect(dialog).not.toContainText(first);
  await dialog.getByRole("button", { name: "Make a new one" }).click();
  await expect(code).toBeVisible();
  const r = await fetch(fresh.url + "/api/pair", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ code: await code.innerText(), name: "Right device" }),
  });
  expect(r.ok).toBe(true);
  await expect(page.getByRole("dialog", { name: "Right device is connected" })).toBeVisible();
});

test("forgetting a login during an outage removes local access without claiming the owner revoked it", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const room = await fresh.workspace("Temporary work");
  const viewer = await join(fresh, "Leila", "viewer", [room]);
  await page.goto(fresh.url + "/settings/this-device#token=" + viewer.token);
  await page.route("**/api/op/devices.sign_out", (route) => route.abort(), { times: 1 });
  await confirmSignOut(page);
  await page.getByRole("button", { name: "Forget login" }).click();
  const dialog = page.getByRole("dialog", { name: "Forget this login?" });
  await expect(dialog).toContainText("Ask the owner to remove the device too");
  await dialog.getByRole("button", { name: "Forget login" }).click();
  await expect(page.getByRole("heading", { name: "Connect this device" })).toBeVisible();
  expect(await page.evaluate((token) => JSON.stringify(localStorage).includes(token), viewer.token)).toBe(
    false,
  );
  await expect(caller(fresh.url, viewer.token)("people.me")).resolves.toMatchObject({ role: "viewer" });
  await fresh.call("devices.revoke", { id: viewer.device_id });
});
