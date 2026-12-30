import type { GenerationSpend, SpendingStatus } from "../../src/contracts";
import { expect, KEYS, test } from "./fixtures";

test.use({ trace: "off", viewport: { width: 420, height: 800 } });

test("the owner can check what counts and see independent media limits change without editing the account", async ({
  fresh,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const workspace = await fresh.workspace("Fictional paper studio");
  const read = () => fresh.call("permissions.spending_limit", {}, workspace) as Promise<SpendingStatus>;
  const saved = await fresh.call(
    "permissions.set_spending_limit",
    {
      workspace_id: workspace,
      revision: (await read()).revision,
      limit: { amount: { minor: 12005, currency: "INR" }, period: "month", timezone: "Asia/Kolkata" },
    },
    workspace,
  );
  const media = () => fresh.call("content.spend", {}, workspace) as Promise<GenerationSpend>;
  await fresh.call(
    "content.paid_limit",
    { units: 3, open_limit: { units: 2 }, always_ask: true, revision: (await media()).revision },
    workspace,
  );
  await page.addInitScript(
    ({ url, token }) => Object.assign(window, { __CHAUSAR__: { url, token, platform: "desktop" } }),
    { url: fresh.url, token: fresh.token },
  );
  await fresh.open(page, "/permissions", workspace);
  const area = page.getByRole("region", { name: "Spending limit", exact: true });
  await expect(area.getByText("Available", { exact: true }).locator("..")).toContainText(/INR\s120\.05/);
  const summary = area.locator("summary").filter({ hasText: "What counts as spent?" });
  await summary.focus();
  await page.keyboard.press("Enter");
  await expect(area.getByText(/A checkout counts as spent/)).toBeVisible();
  await page.keyboard.press("Tab");
  await expect(area.getByRole("button", { name: "Edit spending limit" })).toBeFocused();
  await expect(area.getByText(/owner must approve each paid media request/)).toBeVisible();
  await expect(area.getByText(/room for 2 more/)).toBeVisible();
  await expect(area.getByText(/limit of 3 paid pictures/)).toBeVisible();
  await fresh.call(
    "content.paid_limit",
    { units: 0, open_limit: { units: 0 }, revision: (await media()).revision },
    workspace,
  );
  await expect(area.getByText(/no room for new orders/)).toBeVisible();
  await expect(area.getByText(/Agents and workflows cannot order/)).toBeVisible();
  await expect(area.getByText(/owner must approve each paid media request/)).toBeVisible();
  expect(await area.evaluate((el) => el.scrollWidth <= el.clientWidth + 1)).toBe(true);
  await area.getByRole("button", { name: "Edit media approvals and limits" }).click();
  const dialog = page.getByRole("dialog", { name: "Limit paid generations" });
  await dialog.getByRole("checkbox", { name: /Always ask before agents/ }).click();
  await dialog.getByRole("checkbox", { name: "Videos", exact: true }).click();
  await expect(dialog).toContainText("paid orders · Videos");
  expect((await media()).always_ask).toBe(true);
  await dialog.getByRole("button", { name: "Save limit" }).click();
  await expect(dialog).toBeHidden();
  await expect(area).toContainText("paid orders · Videos");
  expect(await media()).toMatchObject({ always_ask: false, ask_kinds: ["video"], limit: 0, open_limit: 0 });
  expect(await read()).toEqual(saved);
});
