import { test, expect } from "./fixtures";

test("a Mac element reaches chat only after preview, attachment and Send", async ({ page, app }) => {
  const workspace = await app.workspace("Mac element review");
  // The browser fixture never uses the native picker or host Accessibility.
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "platform", { value: "MacIntel" });
    let started = 0;
    Object.assign(window, {
      __CHAUSAR_ELEMENT_PICKER__: true,
      __TAURI__: {
        core: {
          invoke: async (name: string) => {
            if (name !== "pick_element") throw new Error(name);
            if (++started === 1) return { status: "private", text: "Protected fixture" };
            return {
              status: "picked",
              app: "Fixture",
              role: "button",
              text: "Review budget",
              context: "Milestone actions",
            };
          },
        },
      },
    });
  });
  await app.open(page, "/chat/new", workspace);
  const tools = page.getByRole("button", { name: "Tools", exact: true });
  const start = page.getByRole("menuitem", { name: "Pick a Mac element" });
  const dialog = page.getByRole("dialog", { name: "Pick a Mac element" });
  const choose = dialog.getByRole("button", { name: "Choose element" });
  const attach = dialog.getByRole("button", { name: "Add to message" });
  const remove = page.getByRole("button", { name: "Remove Mac element" });

  await tools.press("Enter");
  await start.press("Enter");
  await choose.click();
  await expect(dialog.getByRole("status")).toContainText("Nothing was attached.");
  await expect(page.getByText("Protected fixture")).toHaveCount(0);
  await expect(attach).toHaveCount(0);
  await choose.click();
  await expect(dialog).toContainText("Role: Button");
  await expect(dialog).toContainText("Element text: Review budget");
  await expect(dialog).toContainText("Nearby text: Milestone actions");
  await expect(remove).toHaveCount(0);
  await attach.click();
  await expect(remove).toBeVisible();
  await expect(page.locator("textarea[data-message]")).toBeFocused();
  await expect(page.locator("[data-screen-composer]")).toContainText("Nearby text: Milestone actions");
  expect(await page.evaluate(() => JSON.stringify({ ...localStorage, ...sessionStorage }))).not.toContain(
    "Milestone actions",
  );
  await remove.click();
  await expect(remove).toHaveCount(0);
  await expect(page.getByText("Nearby text: Milestone actions")).toHaveCount(0);

  await tools.press("Enter");
  await start.press("Enter");
  await choose.click();
  await attach.click();
  await page.locator("textarea[data-message]").fill("What does this do?");
  await page.getByRole("button", { name: "Send", exact: true }).click();
  const message = page.getByRole("article").filter({ hasText: "What does this do?" }).first();
  await expect(message).toContainText("App: Fixture");
  await expect(message).toContainText("Role: Button");
  await expect(message).toContainText("Element text: Review budget");
  await expect(message).toContainText("Nearby text: Milestone actions");
});
