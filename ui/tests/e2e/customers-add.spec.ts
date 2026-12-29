import { expect, test } from "./fixtures";
import type { Object as Obj } from "@/contracts";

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

test("lead sources can be recorded, filtered and cleared from Customers", async ({ page, app }) => {
  const ws = await app.workspace("Maple Fixtures");
  await app.call("objects.create", { type: "lead", fields: { name: "Wren Shop", source: "website" } }, ws);
  await app.open(page, "/customers?state=lead", ws);
  await page.getByRole("button", { name: "Add a lead" }).click();
  const add = page.getByRole("dialog", { name: "Add a lead" });
  await add.getByLabel("Name", { exact: true }).fill("Elm Shop");
  await add.getByLabel(/Source/).click();
  await page.getByRole("option", { name: "Referral", exact: true }).click();
  await add.getByRole("button", { name: "Add", exact: true }).click();

  const panel = page.getByRole("complementary", { name: "Details" });
  await expect(panel).toContainText("Referral");
  const result = (await app.call("objects.query", { type: "lead", search: "Elm Shop" }, ws)) as {
    rows: Obj[];
  };
  const lead = result.rows[0]!;
  expect(lead.fields.source).toBe("referral");
  await page.getByRole("combobox", { name: "Filter by source" }).click();
  await page.getByRole("option", { name: "Referral", exact: true }).click();
  await expect(page.getByRole("row", { name: /Elm Shop/ })).toBeVisible();
  await expect(page.getByRole("row", { name: /Wren Shop/ })).toHaveCount(0);

  await panel.getByRole("button", { name: "Change", exact: true }).click();
  const edit = page.getByRole("dialog", { name: "Edit lead" });
  await edit.getByLabel(/Source/).click();
  await page.getByRole("option", { name: "Source not recorded", exact: true }).click();
  await edit.getByRole("button", { name: "Save", exact: true }).click();
  await expect(edit).toBeHidden();
  await expect(panel).toContainText("Source not recorded");
  await expect(page.getByRole("row", { name: /Elm Shop/ })).toHaveCount(0);
  expect(((await app.call("objects.get", { id: lead.id }, ws)) as Obj).fields.source).toBeUndefined();
});

test("customer tag and status edits use the viewed revision and refresh their filters", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Cedar Studio");
  const record = (await app.call(
    "objects.create",
    { type: "customer", fields: { name: "Lark Studio", tags: ["print"] } },
    ws,
  )) as Obj;
  await app.open(page, `/customers?panel=customer:${record.id}`, ws);
  const panel = page.getByRole("complementary", { name: "Details" });
  const edit = page.getByRole("dialog", { name: "Edit tags" });
  await panel.getByRole("button", { name: "Edit tags", exact: true }).click();
  await edit.getByLabel("New tag").fill("repeat");
  await app.call(
    "objects.update",
    { id: record.id, version: record.version, fields: { tags: ["priority"] } },
    ws,
  );
  await edit.getByRole("button", { name: "Save", exact: true }).click();
  await expect(edit.getByText("This record changed since you opened it.")).toBeVisible();
  await expect(edit.getByLabel("New tag")).toHaveValue("repeat");
  await edit.getByRole("button", { name: "Keep my edits" }).click();
  await expect(edit.getByRole("button", { name: "Remove tag priority" })).toBeVisible();
  await expect(edit.getByRole("button", { name: "Remove tag print" })).toHaveCount(0);
  await expect(edit.getByLabel("New tag")).toHaveValue("repeat");
  await edit.getByRole("button", { name: "Cancel", exact: true }).click();

  await expect(panel).toContainText("priority");
  await panel.getByRole("button", { name: "Edit tags", exact: true }).click();
  await edit.getByRole("button", { name: "Remove tag priority", exact: true }).click();
  await edit.getByLabel("New tag").fill("repeat");
  await edit.getByRole("button", { name: "Save", exact: true }).click();
  await expect(edit).toBeHidden();
  await expect(panel).toContainText("repeat");
  await page.getByPlaceholder("Filter by tag").fill("print");
  await expect(page.getByRole("row", { name: /Lark Studio/ })).toHaveCount(0);
  await page.getByPlaceholder("Filter by tag").fill("REPEAT");
  await expect(page.getByRole("row", { name: /Lark Studio/ })).toBeVisible();

  await panel.getByRole("button", { name: "Change status", exact: true }).click();
  await page.getByRole("menuitem", { name: "Mark as former customer", exact: true }).click();
  await page.getByRole("radio", { name: "Former customers", exact: true }).click();
  await expect(page.getByRole("row", { name: /Lark Studio.*Former customer/ })).toBeVisible();
  const stored = (await app.call("objects.get", { id: record.id }, ws)) as Obj;
  expect(stored.state).toBe("churned");
  expect(stored.fields.tags).toEqual(["repeat"]);
});

for (const language of ["en", "hi"] as const) {
  test(`${language}: keep a draft commitment across a status change and review before saving`, async ({
    page,
    app,
  }) => {
    const ws = await app.workspace("Orchid Studio");
    const customer = (await app.call(
      "objects.create",
      { type: "customer", fields: { name: "Orchid" } },
      ws,
    )) as Obj;
    await page.addInitScript((prefs) => localStorage.setItem("chausar.prefs", JSON.stringify(prefs)), {
      language,
      lookedAround: [ws],
    });
    await app.open(page, "/customers?panel=customer:" + customer.id, ws);
    const hi = language === "hi";
    await page.getByRole("button", { name: hi ? "जानकारी जोड़ें" : "Add update", exact: true }).click();
    const form = page.getByRole("dialog", { name: /Orchid/ });
    await form.getByRole("radio", { name: hi ? "वादा" : "Commitment", exact: true }).click();
    const title = form.getByLabel(hi ? "क्या वादा किया था" : "What was promised");
    await title.fill("Bring samples");
    await form.getByLabel(hi ? "तय तारीख" : "Due date").fill("2027-01-04");
    const save = form.getByRole("button", { name: hi ? "सहेजें" : "Save", exact: true });
    const paused = (await app.call(
      "objects.move",
      { id: customer.id, version: customer.version, event: "pause" },
      ws,
    )) as Obj;
    await expect(form).toContainText(hi ? "यह मसौदा खुला रखें" : "Keep this draft open");
    await expect(save).toBeDisabled();
    await expect(title).toHaveValue("Bring samples");
    await app.call("objects.move", { id: customer.id, version: paused.version, event: "resume" }, ws);
    await form.getByRole("button", { name: hi ? "मेरे बदलाव रखें" : "Keep my edits" }).click();
    await expect(title).toHaveValue("Bring samples");
    expect(await app.call("objects.query", { type: "commitment" }, ws)).toMatchObject({ total: 0 });
    await save.click();
    await expect(form).toBeHidden();
    expect(await app.call("objects.query", { type: "commitment" }, ws)).toMatchObject({
      total: 1,
      rows: [{ fields: { to: customer.id, title: "Bring samples", due_on: "2027-01-04" } }],
    });
  });
}
