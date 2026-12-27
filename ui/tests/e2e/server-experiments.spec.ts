import type { Pairing } from "../../src/contracts";
import { expect, test, KEYS } from "./fixtures";

test("only a confirmed choice enables background summaries across this server", async ({ fresh, page }) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good });
  const first = await fresh.workspace("Garden shop");
  const second = await fresh.workspace("Flower shop");
  await fresh.open(page, "/settings", first);
  const search = page.getByRole("searchbox", { name: "Search settings" });
  await search.fill("background summaries");
  await search.press("Enter");
  const group = page.getByRole("group", { name: "Experimental features" });
  await expect(group).toBeFocused();
  const toggle = page.getByRole("switch", { name: /Background chat summaries/ });
  await expect(toggle).not.toBeChecked();
  await toggle.click();
  const confirm = page.getByRole("dialog", { name: "Allow AI charges for background summaries?" });
  await expect(confirm).toContainText("every workspace on this server");
  await confirm.getByRole("button", { name: "Cancel" }).click();
  await expect(toggle).not.toBeChecked();
  await toggle.click();
  await confirm.getByRole("button", { name: "Allow charges and turn on" }).click();
  await expect(toggle).toBeChecked();
  expect(await fresh.call("servers.experiments", {}, second)).toMatchObject({ background_summaries: true });
  await page.reload();
  await expect(toggle).toBeChecked();
  await toggle.click();
  await expect(toggle).not.toBeChecked();
  await page.reload();
  await expect(toggle).not.toBeChecked();
});

test("a teammate cannot open or find experimental features", async ({ app, page }) => {
  const ws = await app.workspace("Members");
  const { code } = (await app.call("devices.pair_start", {
    name: "Assistant",
    role: "member",
    workspaces: [ws],
  })) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await response.json()) as { ok: { token: string } };
  await page.goto(app.url + "/settings/servers?show=experiments#token=" + ok.token);
  await expect(page.getByRole("alert")).toContainText("unavailable here");
  await expect(page.getByRole("switch", { name: /Background chat summaries/ })).toHaveCount(0);
  await page.getByRole("searchbox", { name: "Search settings" }).fill("experimental features");
  await expect(page.getByText("No matching settings")).toBeVisible();
});
