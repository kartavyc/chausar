import type { Page } from "@playwright/test";
import { expect, KEYS, test } from "./fixtures";

const section = (page: Page) => page.getByRole("region", { name: "Approval defaults" });
const accountMode = (page: Page) => section(page).getByRole("combobox", { name: "Account approval default" });
const workspaceMode = (page: Page) =>
  section(page).getByRole("combobox", { name: "Workspace approval mode" });

test("approval defaults follow the account, copy into one workspace, and rejoin live changes", async ({
  fresh,
  context,
  page,
}) => {
  await fresh.call("providers.connect", { id: "openai", key: KEYS.good, base_url: fresh.ai.url });
  const studio = await fresh.workspace("Fictional paper studio");
  const shop = await fresh.workspace("Fictional stationery shop");
  const other = await context.newPage();
  const read = (workspace: string) => fresh.call("permissions.approval_defaults", {}, workspace);
  const choose = async (field: ReturnType<typeof accountMode>, mode: string) => {
    await field.click();
    await page.getByRole("option", { name: mode, exact: true }).click();
  };

  await fresh.open(page, "/permissions", studio);
  await fresh.open(other, "/permissions", shop);
  await expect(accountMode(page)).toHaveText("Standard");
  await expect(accountMode(other)).toHaveText("Standard");

  await choose(accountMode(page), "Ask before sending or publishing");
  await expect(accountMode(other)).toHaveText("Ask before sending or publishing");
  await expect(section(other).getByText("Following the account default.")).toBeVisible();

  await section(page).getByRole("button", { name: "Customize this workspace" }).click();
  await expect(workspaceMode(page)).toHaveText("Ask before sending or publishing");
  expect(await read(studio)).toMatchObject({
    workspace_id: studio,
    customized: true,
    effective: "ask_external",
  });

  await choose(accountMode(page), "Ask before changes too");
  await expect(accountMode(other)).toHaveText("Ask before changes too");
  await expect(workspaceMode(page)).toHaveText("Ask before sending or publishing");
  expect(await read(shop)).toMatchObject({ workspace_id: shop, customized: false, effective: "ask_changes" });

  await choose(workspaceMode(page), "Standard");
  await expect(workspaceMode(page)).toHaveText("Standard");
  expect(await read(studio)).toMatchObject({
    customized: true,
    account: "ask_changes",
    effective: "standard",
  });

  await section(page).getByRole("button", { name: "Use account default" }).click();
  await expect(section(page).getByText("Following the account default.")).toBeVisible();
  expect(await read(studio)).toMatchObject({ customized: false, effective: "ask_changes" });

  await choose(accountMode(page), "Ask before sending or publishing");
  await expect(accountMode(other)).toHaveText("Ask before sending or publishing");
  expect(await read(studio)).toMatchObject({ customized: false, effective: "ask_external" });
  await expect(page.getByRole("heading", { name: "Decided lately" })).toBeVisible();
});
