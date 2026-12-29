/** The records screen: any kind of record listed, narrowed, kept as a view, opened, moved on, and added to. */
import type { Page } from "@playwright/test";
import { expect, test } from "./fixtures";

type Obj = { id: string; state: string | null; title: string; fields: Record<string, unknown> };
type Rows = { rows: Obj[]; total: number };
type Call = (op: string, i?: unknown, ws?: string) => Promise<unknown>;

async function leads(call: Call, ws: string) {
  const make = async (name: string, source: string) =>
    (
      (await call(
        "objects.create",
        {
          type: "lead",
          fields: { name, source, email: `${name.split(" ")[0]?.toLowerCase()}@example.test` },
        },
        ws,
      )) as Obj
    ).id;
  const asha = await make("Asha Verma", "referral");
  const bilal = await make("Bilal Ansari", "website");
  const chitra = await make("Chitra Rao", "referral");
  return { asha, bilal, chitra };
}
async function choose(page: Page, box: ReturnType<Page["getByRole"]>, name: string, option: string | RegExp) {
  await box.getByRole("combobox", { name }).click();
  await page.getByRole("option", { name: option }).click();
}

test("a kind with no screen of its own is listed, narrowed by a filter, and the filter kept as a view", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Bakul Bakery");
  await leads(app.call, ws);
  await app.open(page, "/records?type=lead", ws);
  await expect(page.getByRole("row", { name: /Bilal Ansari/ })).toBeVisible();
  await expect(page.getByRole("row", { name: /Asha Verma/ })).toBeVisible();
  await page.getByRole("button", { name: "Add a filter" }).click();
  const f = page.getByRole("dialog", { name: "Add a filter" });
  await expect(f.getByRole("button", { name: "Add filter" })).toHaveAttribute("aria-disabled", "true");
  await choose(page, f, "Filter by", "Source");
  await choose(page, f, "Where it", /^is$/);
  await choose(page, f, "Value", "Referral");
  await f.getByRole("button", { name: "Add filter" }).click();
  await expect(page.getByRole("list", { name: "Filters in use" })).toContainText("Source is Referral");
  await expect(page.getByRole("row", { name: /Bilal Ansari/ })).toHaveCount(0);
  await expect(page.getByRole("row", { name: /Chitra Rao/ })).toBeVisible();
  // Keep it, leave, and open it again from the views.
  await page.getByRole("button", { name: "Views" }).click();
  await page.getByRole("menuitem", { name: "Save this view" }).click();
  const s = page.getByRole("dialog", { name: "Save this view" });
  await s.getByLabel("Name").fill("Referrals");
  await s.getByRole("button", { name: "Save", exact: true }).click();
  await expect(s).toBeHidden();
  const kept = (await app.call("objects.query", { type: "saved_view" }, ws)) as Rows;
  expect(kept.rows[0]?.fields).toMatchObject({
    of: "lead",
    filters: [{ field: "source", op: "eq", value: "referral" }],
  });
  await page.goto(`${app.url}/records?type=lead`);
  await expect(page.getByRole("row", { name: /Bilal Ansari/ })).toBeVisible();
  await page.getByRole("button", { name: "Views" }).click();
  await page.getByRole("menuitemcheckbox", { name: "Referrals" }).click();
  await expect(page.getByRole("list", { name: "Filters in use" })).toContainText("Source is Referral");
  await expect(page.getByRole("row", { name: /Bilal Ansari/ })).toHaveCount(0);
  // A filter comes off with one press.
  await page.getByRole("button", { name: /Remove filter: Source is Referral/ }).click();
  await expect(page.getByRole("row", { name: /Bilal Ansari/ })).toBeVisible();
});

test("a record opens with its fields, evidence, history and the steps its kind allows", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Bakul Bakery");
  const { asha } = await leads(app.call, ws);
  await app.call(
    "objects.create",
    { type: "evidence", fields: { title: "Enquiry email, 3 November", kind: "message", about: [asha] } },
    ws,
  );
  await app.open(page, `/records?type=lead&panel=entry:${asha}`, ws);
  const p = page.getByRole("complementary", { name: "Details" });
  await expect(p.getByText("Asha Verma").first()).toBeVisible();
  await expect(p.getByText("asha@example.test")).toBeVisible();
  await expect(p.getByRole("region", { name: "Evidence" })).toContainText("Enquiry email, 3 November");
  await expect(p.getByRole("region", { name: "Where the values came from" })).toContainText("You");
  // Only the steps this state allows are offered.
  await expect(p.getByRole("button", { name: "Mark contacted" })).toBeVisible();
  await expect(p.getByRole("button", { name: "Convert to customer" })).toHaveCount(0);
  await p.getByRole("button", { name: "Mark contacted" }).click();
  await expect(p.getByRole("button", { name: "Qualify" })).toBeVisible();
  await expect(p.getByRole("region", { name: "What happened" })).toContainText("Moved from New to Contacted");
  expect(((await app.call("objects.get", { id: asha }, ws)) as Obj).state).toBe("contacted");
  // A step that cannot be undone asks first, and does nothing until told to.
  await p.getByRole("button", { name: "Qualify" }).click();
  await p.getByRole("button", { name: "Convert to customer" }).click();
  const ask = page.getByRole("dialog", { name: /Move to Converted/ });
  await expect(ask).toBeVisible();
  expect(((await app.call("objects.get", { id: asha }, ws)) as Obj).state).toBe("qualified");
  await ask.getByRole("button", { name: "Convert to customer" }).click();
  await expect
    .poll(async () => ((await app.call("objects.get", { id: asha }, ws)) as Obj).state)
    .toBe("converted");
});

test("a record is added from a form made from its kind, and changed", async ({ page, app }) => {
  const ws = await app.workspace("Bakul Bakery");
  await app.open(page, "/records?type=lead", ws);
  await expect(page.getByText("No leads yet")).toBeVisible();
  await page.getByRole("button", { name: "Add a lead" }).click();
  const w = page.getByRole("dialog", { name: "Add a lead" });
  await expect(w.getByRole("button", { name: "Add", exact: true })).toHaveAttribute("aria-disabled", "true");
  await w.getByLabel("Name").fill("Divya Menon");
  await w.getByLabel("Email").fill("divya@example.test");
  await choose(page, w, "Source", "Event");
  await w.getByRole("button", { name: "Add", exact: true }).click();
  await expect(w).toBeHidden();
  const found = (await app.call("objects.query", { type: "lead" }, ws)) as Rows;
  expect(found.rows[0]?.fields).toMatchObject({ name: "Divya Menon", source: "event" });
  expect(found.rows[0]?.fields.phone).toBeUndefined();
  const p = page.getByRole("complementary", { name: "Details" });
  await p.getByRole("button", { name: "Change", exact: true }).click();
  const c = page.getByRole("dialog", { name: "Edit lead", exact: true });
  await c.getByLabel("Company").fill("Menon Textiles");
  await c.getByRole("button", { name: "Save", exact: true }).click();
  await expect
    .poll(
      async () => ((await app.call("objects.query", { type: "lead" }, ws)) as Rows).rows[0]?.fields.company,
    )
    .toBe("Menon Textiles");
  await expect(p.getByRole("region", { name: "What happened" })).toContainText(
    "Company: empty to Menon Textiles",
  );
});

test("a field is added to a kind and a new kind of record is made, with no developer", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Bakul Bakery");
  await app.open(page, "/records?type=lead", ws);
  await page.getByRole("button", { name: "Add a field" }).click();
  const a = page.getByRole("dialog", { name: "Add a field to lead" });
  await expect(a.getByRole("button", { name: "Add field" })).toHaveAttribute("aria-disabled", "true");
  await a.getByLabel("What it is called").fill("Wedding date");
  await choose(page, a, "What goes in it", "Date");
  await a.getByRole("button", { name: "Add field" }).click();
  await expect(a).toBeHidden();
  await page.getByRole("button", { name: "Add a lead" }).click();
  await expect(page.getByRole("dialog", { name: "Add a lead" }).getByLabel("Wedding date")).toBeVisible();
  await page.keyboard.press("Escape");
  // A kind from nothing.
  await page.getByRole("main").getByRole("button", { name: "More", exact: true }).click();
  await page.getByRole("menuitem", { name: "Add a kind of record" }).click();
  const k = page.getByRole("dialog", { name: "Add a kind of record" });
  await k.getByLabel("What one of them is called").fill("Vehicle");
  await k.getByRole("button", { name: "Add", exact: true }).click();
  await expect(k).toBeHidden();
  await expect(page).toHaveURL(/type=vehicle/);
  await page.getByRole("button", { name: "Add a vehicle" }).click();
  const v = page.getByRole("dialog", { name: "Add a vehicle" });
  await v.getByLabel("Name").fill("Delivery van");
  await v.getByRole("button", { name: "Add", exact: true }).click();
  await expect
    .poll(async () => ((await app.call("objects.query", { type: "vehicle" }, ws)) as Rows).total)
    .toBe(1);
});

test("money documents are listed here but changed on their own screen", async ({ page, app }) => {
  const ws = await app.workspace("Bakul Bakery");
  const who = (
    (await app.call("objects.create", { type: "customer", fields: { name: "Asha Traders" } }, ws)) as Obj
  ).id;
  await app.call(
    "money.invoice_create",
    { customer: who, lines: [{ description: "Cake", qty: 1, unit_minor: 100_000 }] },
    ws,
  );
  await app.open(page, "/records?type=invoice", ws);
  await expect(page.getByRole("row", { name: /Asha Traders/ })).toBeVisible();
  await expect(page.getByRole("button", { name: "Add an invoice" })).toHaveAttribute("aria-disabled", "true");
  await expect(page.getByRole("button", { name: "Add a field" })).toHaveCount(0);
});
