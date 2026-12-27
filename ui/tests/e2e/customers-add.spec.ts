import { expect, test } from "./fixtures";

test("a customer can be added by hand and opens at once", async ({ page, app }) => {
  const ws = await app.workspace("Bakul Bakery");
  await app.open(page, "/customers", ws);
  await page.getByRole("button", { name: "Add a customer" }).click();
  const w = page.getByRole("dialog", { name: "Add a customer" });
  await expect(w.getByRole("button", { name: "Add", exact: true })).toHaveAttribute("aria-disabled", "true");
  await w.getByLabel("Name").fill("Asha Rao");
  await w.getByLabel("Phone").fill("+91 98000 00111");
  await w.getByRole("button", { name: "Add", exact: true }).click();
  await expect(w).toBeHidden();
  await expect(page.getByRole("row", { name: /Asha Rao/ })).toBeVisible();
  const found = (await app.call("objects.query", { type: "customer" }, ws)) as {
    rows: { fields: Record<string, unknown> }[];
  };
  expect(found.rows[0]?.fields).toMatchObject({ name: "Asha Rao", phone: expect.stringContaining("98000") });
  expect(found.rows[0]?.fields.email).toBeUndefined();
});
