import type { Pairing } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

test("background reviews are off and require a supported account and owner consent", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const ws = await fresh.workspace("Garden shop");
  await fresh.open(page, "/settings", ws);
  const search = page.getByRole("searchbox", { name: "Search settings" });
  await search.fill("background reviews");
  await search.press("Enter");
  const group = page.getByRole("group", { name: "Background reviews" });
  await expect(group).toBeFocused();
  await expect(group.getByText("Background reviews are off.")).toBeVisible();
  await expect(group.getByLabel("Daily spending cap in US dollars")).toBeEmpty();
  await expect(group.getByRole("button", { name: "Allow background reviews" })).toBeDisabled();
  await expect(
    group.getByRole("checkbox", { name: "Send me an in-app notice when a follow-up suggestion is ready." }),
  ).not.toBeChecked();
});

test("a teammate cannot open or find background review settings", async ({ app, page }) => {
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
  await expect(page.getByRole("group", { name: "Background reviews" })).toHaveCount(0);
  await page.getByRole("searchbox", { name: "Search settings" }).fill("background reviews");
  await expect(page.getByText("No matching settings")).toBeVisible();
});
