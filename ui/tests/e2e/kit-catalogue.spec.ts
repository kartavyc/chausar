import { expect, test } from "@playwright/test";
import { createServer } from "vite";
import { reach } from "./reach";

// The stories entry is deliberately absent from the production bundle.
let server: Awaited<ReturnType<typeof createServer>>;
test.beforeAll(async () => {
  server = await createServer({
    server: { host: "127.0.0.1", port: 0, open: false, hmr: false, watch: null },
    logLevel: "error",
  });
  await server.listen();
});
test.afterAll(async () => {
  await server?.close();
});
test("keyboard interactions recover in the local Kit catalogue", async ({ page }) => {
  const address = server.httpServer?.address();
  if (!address || typeof address === "string") throw new Error("Missing local story server");
  await page.goto(`http://127.0.0.1:${address.port}/tests/stories/`);

  const search = page.getByRole("searchbox", { name: "Search sample states" });
  await reach(page, search);
  await search.fill("needs you");
  const states = page.getByRole("region", { name: "States" });
  await expect(states.getByText("Needs you", { exact: true })).toBeVisible();
  await expect(states.getByText("In line", { exact: true })).toHaveCount(0);
  await search.press("Escape");
  await expect(search).toHaveValue("");
  await expect(states.getByText("In line", { exact: true })).toBeVisible();

  const name = page.getByRole("textbox", { name: "Sample name" });
  await name.fill("A fictional sample name");
  await expect(name).toHaveAttribute("aria-invalid", "true");
  await expect(name).toHaveAccessibleDescription("Use 20 characters or fewer.");
  await name.fill("Asha");
  await expect(name).not.toHaveAttribute("aria-invalid", "true");
  await expect(name).toHaveAccessibleDescription("Enter any fictional name.");

  const opener = page.getByRole("button", { name: "Open sample dialog" }).last();
  await reach(page, opener);
  await page.keyboard.press("Enter");
  const dialog = page.getByRole("dialog", { name: "Sample dialog" });
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(opener).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(dialog).toBeVisible();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toBeHidden();
  await expect(opener).toBeFocused();

  const iconOpener = page.getByRole("button", { name: "Open sample dialog" }).first();
  await iconOpener.focus();
  await page.keyboard.press("Enter");
  await expect(dialog).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(iconOpener).toBeFocused();
});
