/** The money screen's own flows: write an invoice, offers and orders, repeating bills, expenses, the bank file, what is expected, what customers cost. */
import type { Page } from "@playwright/test";
import { desktopComputers } from "./computers";
import { expect, test } from "./fixtures";

type Obj = { id: string; state: string | null; title: string; fields: Record<string, unknown> };
type Rows = { rows: Obj[]; total: number };

const customer = async (
  call: (op: string, i?: unknown, ws?: string) => Promise<unknown>,
  ws: string,
  name = "Asha Traders",
) => ((await call("objects.create", { type: "customer", fields: { name } }, ws)) as Obj).id;

async function pick(page: Page, dialog: ReturnType<Page["getByRole"]>, who: string) {
  await dialog.getByRole("combobox", { name: "Customer" }).click();
  await page.getByRole("option", { name: who }).click();
}
async function oneLine(dialog: ReturnType<Page["getByRole"]>, what: string, price: string) {
  await dialog.getByLabel("Description").fill(what);
  await dialog.getByLabel("Price of one").fill(price);
}
async function menu(page: Page, item: string) {
  await page.getByRole("button", { name: "New", exact: true }).click();
  await page.getByRole("menuitem", { name: item }).click();
}

async function more(page: Page, name: string) {
  await page.getByRole("button", { name: "More views", exact: true }).click();
  await page.getByRole("menuitem", { name, exact: true }).click();
}

async function importStatement(page: Page, lines: string[]) {
  await page.getByRole("button", { name: "Bring in a statement" }).click();
  const dialog = page.getByRole("dialog", { name: "Bring in a bank statement" });
  const csv = ["Date,Description,Credit,Debit,Reference", ...lines].join("\n");
  await dialog.getByLabel("Or paste it here").fill(csv);
  await dialog.getByRole("button", { name: "Look at it" }).click();
  await expect(dialog.getByText(`${lines.length} lines will come in`)).toBeVisible();
  await dialog.getByRole("button", { name: `Bring in ${lines.length} lines` }).click();
  await expect(dialog.getByRole("status")).toContainText(`${lines.length} lines brought in`);
  await dialog.getByRole("button", { name: "Done" }).click();
}

test("an empty Money page waits for a choice before adding the first customer", async ({ page, app }) => {
  const ws = await app.workspace("Garden Paper");
  await app.open(page, "/money", ws);
  const add = page.getByRole("button", { name: "Add a customer", exact: true });
  const form = page.getByRole("dialog", { name: "Add a customer" });
  await expect(add).toBeVisible();
  await expect(form).toHaveCount(0);
  await add.press("Enter");
  await expect(form).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(form).toHaveCount(0);
  await add.click();
  await form.getByLabel("Name", { exact: true }).fill("Meera Patel");
  await form.getByRole("button", { name: "Add", exact: true }).click();
  await expect(form).toHaveCount(0);
  await expect(page.getByRole("complementary", { name: "Details" })).toContainText("Meera Patel");
  await page.getByRole("button", { name: "Close panel", exact: true }).click();
  await expect(page.getByRole("button", { name: "Write an invoice", exact: true })).toBeVisible();
  await expect(add).toHaveCount(0);
});

test("an invoice is written from the money screen and waits as a draft", async ({ page, app }) => {
  const ws = await app.workspace("Bakul Bakery");
  await customer(app.call, ws);
  await app.open(page, "/money", ws);
  await menu(page, "Write an invoice");
  const w = page.getByRole("dialog", { name: "Write an invoice" });
  await expect(w.getByRole("button", { name: "Save draft" })).toHaveAttribute("aria-disabled", "true");
  await pick(page, w, "Asha Traders");
  await oneLine(w, "Birthday cake, two kilos", "1800");
  await w.getByLabel("Tax %").fill("5");
  await w.getByRole("button", { name: "Save draft" }).click();
  await expect(w).toBeHidden();
  const found = (await app.call("objects.query", { type: "invoice" }, ws)) as Rows;
  expect(found.total).toBe(1);
  expect(found.rows[0]?.state).toBe("draft");
  expect(found.rows[0]?.fields.total).toMatchObject({ minor: 189_000 });
});

test("an offer is sent, agreed, becomes an order, and the order is invoiced", async ({ page, app }) => {
  const ws = await app.workspace("Bakul Bakery");
  await customer(app.call, ws);
  await app.open(page, "/money", ws);
  await more(page, "Offers");
  await expect(page.getByText("No offers yet")).toBeVisible();
  await menu(page, "Write an offer");
  const w = page.getByRole("dialog", { name: "Write an offer" });
  await pick(page, w, "Asha Traders");
  await oneLine(w, "Wedding cake", "15000");
  await w.getByRole("button", { name: "Save offer" }).click();
  await expect(w).toBeHidden();
  // Nothing is sent from here: it is only marked as sent.
  await page.getByRole("button", { name: "Mark as sent" }).click();
  const panel = page.getByRole("complementary", { name: "Details" });
  await expect(panel.getByText("With the customer")).toBeVisible();
  await page.getByRole("button", { name: "They said yes" }).click();
  await page.getByRole("button", { name: "Yes, make the order" }).click();
  await expect(page.getByRole("button", { name: "Write the invoice" })).toBeVisible();
  const orders = (await app.call("objects.query", { type: "order" }, ws)) as Rows;
  expect(orders.total).toBe(1);
  expect((await app.call("objects.query", { type: "offer" }, ws)) as Rows).toMatchObject({
    rows: [{ state: "accepted" }],
  });
  await page.getByRole("button", { name: "Write the invoice" }).click();
  await expect
    .poll(async () => ((await app.call("objects.query", { type: "invoice" }, ws)) as Rows).total)
    .toBe(1);
  const inv = ((await app.call("objects.query", { type: "invoice" }, ws)) as Rows).rows[0];
  expect(inv?.fields.total).toMatchObject({ minor: 1_500_000 });
});

test("an offer can be said no to, and an order delivered and closed", async ({ page, app }) => {
  const ws = await app.workspace("Bakul Bakery");
  const who = await customer(app.call, ws);
  const line = [{ description: "Cupcakes, a dozen", qty: 1, unit_minor: 60_000 }];
  const offer = (await app.call("money.offer_save", { customer: who, lines: line }, ws)) as Obj;
  await app.call("money.offer_send", { id: offer.id }, ws);
  await app.open(page, `/money?panel=doc:${offer.id}`, ws);
  await page.getByRole("button", { name: "They said no" }).click();
  const panel = page.getByRole("complementary", { name: "Details" });
  await expect(panel.getByText("Said no")).toBeVisible();
  const order = (await app.call("money.order_create", { customer: who, lines: line }, ws)) as Obj;
  await page.goto(`${app.url}/money?tab=orders&panel=doc:${order.id}`);
  await page.getByRole("button", { name: "Mark delivered" }).click();
  await expect(panel.getByText("Delivered", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Close it" }).click();
  await expect(panel.getByText("Closed", { exact: true })).toBeVisible();
});

test("a repeating bill is set up and raises a draft invoice when it is due", async ({ page, app }) => {
  const ws = await app.workspace("Bakul Bakery");
  await customer(app.call, ws);
  await app.open(page, "/money", ws);
  await more(page, "Repeating");
  await expect(page.getByText("No repeating bills yet")).toBeVisible();
  await menu(page, "Set up a repeating bill");
  const w = page.getByRole("dialog", { name: "Set up a repeating bill" });
  await pick(page, w, "Asha Traders");
  await w.getByLabel("Name of the plan").fill("Monthly bread supply");
  await oneLine(w, "Bread, forty loaves a week", "8000");
  await w.getByRole("button", { name: "Start plan" }).click();
  await expect(w).toBeHidden();
  await page.getByRole("button", { name: "Close panel", exact: true }).click();
  await page.getByRole("button", { name: "Raise what is due now" }).click();
  await expect(page.getByRole("status")).toContainText("1 draft invoices raised");
  const inv = (await app.call("objects.query", { type: "invoice" }, ws)) as Rows;
  expect(inv).toMatchObject({ total: 1, rows: [{ state: "draft" }] });
  // What it brings in each month is on the page that says what is expected.
  await more(page, "Expected");
  await expect(page.getByText(/Together they bring in/)).toBeVisible();
});

test("an expense is recorded and counts toward what winning customers cost", async ({ page, app }) => {
  const ws = await app.workspace("Bakul Bakery");
  await app.open(page, "/money", ws);
  await menu(page, "Record an expense");
  const w = page.getByRole("dialog", { name: "Record an expense" });
  await expect(w.getByRole("button", { name: "Save expense" })).toHaveAttribute("aria-disabled", "true");
  await w.getByLabel("What it was for").fill("Handbills for the market");
  await w.getByLabel("Amount").fill("2500");
  await w.getByRole("combobox", { name: "Kind of cost" }).click();
  await page.getByRole("option", { name: /Marketing/ }).click();
  await w.getByRole("button", { name: "Save expense" }).click();
  await expect(w).toBeHidden();
  const e = (await app.call("objects.query", { type: "expense" }, ws)) as Rows;
  expect(e.rows[0]?.fields).toMatchObject({ category: "marketing", amount: { minor: 250_000 } });
  await page.getByRole("button", { name: "Close panel", exact: true }).click();
  await page.getByRole("radio", { name: "Expenses", exact: true }).click();
  await expect(page.getByRole("row", { name: /Handbills/ })).toBeVisible();
});

test("a bank file is brought in, read, matched to an invoice, and the payment is recorded", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Bakul Bakery");
  const who = await customer(app.call, ws);
  const inv = (await app.call(
    "money.invoice_create",
    { customer: who, lines: [{ description: "Cake", qty: 1, unit_minor: 300_000 }] },
    ws,
  )) as Obj;
  const issued = (await app.call("money.invoice_issue", { id: inv.id, issue_date: "2026-11-01" }, ws)) as Obj;
  await app.open(page, "/money", ws);
  await more(page, "Bank");
  await expect(page.getByText("No statement lines here")).toBeVisible();
  await importStatement(page, [
    "2026-11-03,UPI Asha Traders cake,3000.00,,UPI1",
    "2026-11-04,Flour supplier,,1200.00,NEFT2",
  ]);
  expect(((await app.call("objects.query", { type: "payment" }, ws)) as Rows).total).toBe(0);
  await page.getByRole("row", { name: /Asha Traders cake/ }).click();
  const m = page.getByRole("dialog", { name: "Review a statement line" });
  const invoiceLabel = `${issued.fields.number} · Asha Traders`;
  await expect(m.getByText("Owner-supplied CSV · Reference: UPI1")).toBeVisible();
  await m
    .getByRole("listitem")
    .filter({ hasText: invoiceLabel })
    .getByRole("button", { name: "Review new payment" })
    .click();
  await expect(m.getByText(invoiceLabel)).toBeVisible();
  await expect(m.getByText("Record ₹3,000 as a new payment on this invoice.")).toBeVisible();
  expect(((await app.call("objects.query", { type: "payment" }, ws)) as Rows).total).toBe(0);
  await m.getByRole("button", { name: "Record new payment" }).click();
  await expect(m).toBeHidden();
  const payments = (await app.call("objects.query", { type: "payment" }, ws)) as Rows;
  expect(payments).toMatchObject({
    total: 1,
    rows: [
      {
        state: "cleared",
        fields: {
          amount: { minor: 300_000, currency: "INR" },
          allocations: [{ invoice: inv.id, minor: 300_000 }],
          received_on: "2026-11-03",
          reference: "UPI1",
        },
      },
    ],
  });
  expect(await app.call("money.bank_lines", { state: "matched" }, ws)).toMatchObject([
    { reference: "UPI1", payment_id: payments.rows[0]?.id },
  ]);
  expect(await app.call("objects.get", { id: inv.id }, ws)).toMatchObject({
    state: "paid",
    fields: { balance: { minor: 0, currency: "INR" } },
  });

  const cost = page.getByRole("row", { name: /Flour supplier/ });
  await cost.getByRole("button", { name: "Set aside" }).click();
  await expect(page.getByText("No statement lines here")).toBeVisible();
  await page.getByRole("radio", { name: "Set aside", exact: true }).click();
  await cost.getByRole("button", { name: "Bring back" }).click();
  await page.getByRole("radio", { name: "Not matched", exact: true }).click();
  await expect(cost.getByRole("button", { name: "Set aside" })).toBeVisible();
});

test("a statement line links to an existing receipt without recording a second payment", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Bakul Bakery");
  const who = await customer(app.call, ws);
  const invoice = (await app.call(
    "money.invoice_create",
    { customer: who, lines: [{ description: "Cake order", qty: 1, unit_minor: 800_000 }] },
    ws,
  )) as Obj;
  await app.call("money.invoice_issue", { id: invoice.id, issue_date: "2026-11-01" }, ws);
  const receipt = (await app.call(
    "money.payment_record",
    {
      invoice: invoice.id,
      amount_minor: 300_000,
      method: "bank_transfer",
      received_on: "2026-11-03",
      reference: "UPI2",
    },
    ws,
  )) as Obj;
  const before = await app.call("objects.get", { id: invoice.id }, ws);
  expect(before).toMatchObject({ state: "part_paid", fields: { balance: { minor: 500_000 } } });

  await app.open(page, "/money?tab=bank", ws);
  await importStatement(page, ["2026-11-03,UPI Asha Traders cake order,3000.00,,UPI2"]);
  await page.getByRole("row", { name: /Asha Traders cake order/ }).click();
  const m = page.getByRole("dialog", { name: "Review a statement line" });
  const candidate = m.getByRole("listitem").filter({ hasText: `Receipt ${receipt.id}` });
  await expect(candidate.getByText("Matching transfer reference", { exact: false })).toBeVisible();
  await expect(m.getByRole("button", { name: "Review new payment" })).toHaveCount(0);
  await candidate.getByRole("button", { name: "Review receipt" }).click();
  await expect(m.getByText("The invoice balance stays the same.", { exact: false })).toBeVisible();
  expect(await app.call("money.bank_lines", { state: "matched" }, ws)).toEqual([]);
  await m.getByRole("button", { name: "Link existing receipt" }).click();
  await expect(m).toBeHidden();

  expect(await app.call("money.bank_lines", { state: "matched" }, ws)).toMatchObject([
    { reference: "UPI2", payment_id: receipt.id },
  ]);
  expect(await app.call("objects.query", { type: "payment" }, ws)).toMatchObject({
    total: 1,
    rows: [{ id: receipt.id, state: "cleared" }],
  });
  expect(await app.call("objects.get", { id: invoice.id }, ws)).toEqual(before);
});

test("a repeated payment reference needs review before counting a second receipt", async ({ page, app }) => {
  const ws = await app.workspace("Cedar Example");
  const who = await customer(app.call, ws);
  const invoice = (await app.call(
    "money.invoice_create",
    { customer: who, lines: [{ description: "Fixture work", unit_minor: 50000 }] },
    ws,
  )) as Obj;
  await app.call("money.invoice_issue", { id: invoice.id }, ws);
  const input = { invoice: invoice.id, amount_minor: 12345, reference: "Cedar-354" };
  await app.call("money.payment_record", input, ws);
  await app.open(page, `/money?panel=invoice:${invoice.id}`, ws);
  await page.getByRole("button", { name: "Record a payment" }).click();
  const dialog = page.getByRole("dialog", { name: "Record a payment" });
  await dialog.getByLabel("Amount received").fill("123.45");
  const reference = dialog.getByLabel("Payment reference");
  await reference.fill(input.reference);
  const record = dialog.getByRole("button", { name: "Record payment", exact: true });
  await record.click();
  await expect(dialog.getByRole("alert")).toContainText("already recorded");
  const another = dialog.getByRole("button", { name: "Record another payment" });
  await expect(another).toBeDisabled();
  const verify = dialog.getByRole("checkbox", { name: "I verified that this is a separate payment" });
  await verify.check();
  await reference.fill("Cedar-355");
  await expect(verify).toHaveCount(0);
  await reference.fill(input.reference);
  await record.click();
  await expect(verify).not.toBeChecked();
  await expect(another).toBeDisabled();
  const books = () => app.call("money.summary", {}, ws);
  expect(await books()).toMatchObject({ received: { INR: { minor: 12345 } } });
  await verify.check();
  await another.click();
  await expect(dialog).toBeHidden();
  expect(await books()).toMatchObject({ received: { INR: { minor: 24690 } } });
});

test("issuing an invoice puts its PDF in Files, where it stays", async ({ page, app }) => {
  const ws = await app.workspace("Bakul Bakery");
  const who = await customer(app.call, ws);
  await app.call(
    "objects.update",
    { id: who, fields: { address: "14 Station Road", tax_id: "27AAPFU0939F1ZV" } },
    ws,
  );
  const inv = (await app.call(
    "money.invoice_create",
    {
      customer: who,
      lines: [{ description: "Cake", qty: 1, unit_minor: 300_000, code: "1905" }],
      seller_tax_id: "29ZZZZZ9999Z1Z4",
      place_of_supply: "27",
      tax_treatment: "igst",
      reverse_charge: false,
    },
    ws,
  )) as Obj;
  await app.open(page, `/money?panel=invoice:${inv.id}`, ws);
  // Before issuing, the paper says what it still lacks.
  await expect(page.getByRole("region", { name: "What the paper lacks" })).toContainText(
    "Your business address",
  );
  await page.getByRole("button", { name: "Issue", exact: true }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Issue", exact: true }).click();
  await page.getByRole("button", { name: "Open the PDF in Files" }).click();
  await expect(page).toHaveURL(/\/files\?path=Invoices/);
  await expect(page.getByRole("heading", { name: /^Invoice INV-/ })).toBeVisible();
  // It was not asked for twice: one file, and it cannot be put in the trash.
  const list = (await app.call("files.list", { path: "Invoices" }, ws)) as { name: string }[];
  expect(list.filter((f) => f.name.startsWith("Invoice"))).toHaveLength(1);
  const gone = await app.call("files.remove", { path: `Invoices/${list[0]?.name}` }, ws).then(
    () => "removed",
    (e: Error) => e.message,
  );
  expect(gone).toContain("kept exactly as it was issued");
});

test("a bank file that writes Dr and Cr shows money in and out before anything is booked", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Bakul Bakery");
  await app.open(page, "/money?tab=bank", ws);
  await page.getByRole("button", { name: "Bring in a statement" }).click();
  const w = page.getByRole("dialog", { name: "Bring in a bank statement" });
  // One file with the letters beside the amount, then one with a column of their own.
  const beside = [
    "Date,Narration,Amount",
    '2026-11-03,UPI Asha Traders cake,"3,000.00 CR"',
    "2026-11-04,Flour supplier,1200.00 DR",
  ].join("\n");
  await w.getByLabel("Or paste it here").fill(beside);
  await w.getByRole("button", { name: "Look at it" }).click();
  await expect(w.getByText("2 lines will come in")).toBeVisible();
  const lines = w.getByRole("listitem");
  await expect(lines.filter({ hasText: "UPI Asha Traders cake" })).toContainText("In");
  await expect(lines.filter({ hasText: "UPI Asha Traders cake" })).toContainText("3,000");
  await expect(lines.filter({ hasText: "Flour supplier" })).toContainText("Out");
  const column = [
    "Date,Narration,Amount,Dr/Cr",
    "2026-11-03,UPI Asha Traders cake,3000.00,Cr",
    "2026-11-04,Flour supplier,1200.00,Dr",
  ].join("\n");
  await w.getByLabel("Or paste it here").fill(column);
  await w.getByRole("button", { name: "Look at it" }).click();
  await expect(lines.filter({ hasText: "Flour supplier" })).toContainText("Out");
  await w.getByRole("button", { name: "Bring in 2 lines" }).click();
  await expect(w.getByRole("status")).toContainText("2 lines brought in");
  const got = (await app.call("money.bank_lines", {}, ws)) as { amount_minor: number }[];
  expect(got.map((l) => l.amount_minor).sort((a, b) => a - b)).toEqual([-120_000, 300_000]);
});

test("what is expected is a projection that says what it rests on", async ({ page, app }) => {
  const ws = await app.workspace("Bakul Bakery");
  const who = await customer(app.call, ws);
  const inv = (await app.call(
    "money.invoice_create",
    { customer: who, lines: [{ description: "Cake", qty: 1, unit_minor: 500_000 }] },
    ws,
  )) as Obj;
  await app.call("money.invoice_issue", { id: inv.id }, ws);
  await app.open(page, "/money", ws);
  await more(page, "Expected");
  await expect(page.getByText(/A projection, not a promise/)).toBeVisible();
  await page.getByText("What this rests on").click();
  await expect(page.getByRole("listitem").filter({ hasText: /./ }).first()).toBeVisible();
  // The figure for what is already owed opens the invoice behind it.
  await page
    .getByRole("button", { name: /Already owed.*Show what it is made of/ })
    .first()
    .click();
  await expect(page.getByRole("dialog")).toContainText("The records this was added up from");
});

test("what winning a customer costs is labelled an estimate and opens the customers counted", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Bakul Bakery");
  const who = await customer(app.call, ws);
  await app.call(
    "money.expense_record",
    {
      description: "Handbills",
      amount_minor: 500_000,
      currency: "INR",
      category: "marketing",
      spent_on: new Date().toISOString().slice(0, 10),
    },
    ws,
  );
  const inv = (await app.call(
    "money.invoice_create",
    { customer: who, lines: [{ description: "Cake", qty: 1, unit_minor: 300_000 }] },
    ws,
  )) as Obj;
  await app.call("money.invoice_issue", { id: inv.id }, ws);
  await app.open(page, "/money", ws);
  await more(page, "Customers");
  await expect(page.getByText("An estimate")).toBeVisible();
  await expect(
    page.getByText("Cost of winning one customer").locator("xpath=following-sibling::dd[1]"),
  ).toContainText("5,000");
  await page.getByRole("button", { name: /Customers won: 1/ }).click();
  await expect(page.getByRole("dialog")).toContainText("Asha Traders");
  await page.keyboard.press("Escape");
  await page.getByText("How this is worked out").click();
  await expect(page.getByText(/first invoice/i).first()).toBeVisible();
});

test("a recorded payment is never called a draft", async ({ page, app }) => {
  const ws = await app.workspace("Bakul Bakery");
  const who = await customer(app.call, ws);
  const inv = (await app.call(
    "money.invoice_create",
    { customer: who, lines: [{ description: "Cake", qty: 1, unit_minor: 300_000 }] },
    ws,
  )) as Obj;
  await app.call("money.invoice_issue", { id: inv.id }, ws);
  await app.call("money.payment_record", { invoice: inv.id, amount_minor: 100_000, method: "upi" }, ws);
  await app.open(page, "/money?view=payment", ws);
  await expect(page.getByRole("row", { name: /Payment of/ })).toBeVisible();
  await expect(page.getByText("Draft payment")).toHaveCount(0);
});

test("Money keeps unmatched credits outside collections and opens only the selected buyer's receipt", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Sona Pottery");
  await page.setViewportSize({ width: 1280, height: 820 });
  await desktopComputers(page, app, ws, []);
  const call = (op: string, input: unknown = {}) => app.call(op, input, ws);
  const issue = async (name: string, unit_minor: number) => {
    const who = await customer(app.call, ws, name);
    const draft = (await call("money.invoice_create", {
      customer: who,
      lines: [{ description: "Pottery", qty: 1, unit_minor }],
    })) as Obj;
    return (await call("money.invoice_issue", { id: draft.id })) as Obj;
  };
  const meera = await issue("Meera", 1_200_000);
  const asha = await issue("Asha", 350_000);
  const receipt = (await call("money.payment_record", {
    invoice: meera.id,
    amount_minor: 750_000,
    method: "upi",
    reference: "Fixture UPI",
  })) as Obj;
  const before = (await call("money.summary")) as { to: string };
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "platform", { value: "MacIntel" });
  });
  await page.goto("http://tauri.localhost/");
  await page
    .getByRole("navigation", { name: "Main" })
    .getByRole("link", { name: "Money", exact: true })
    .click();
  const group = page.getByRole("radiogroup", { name: "What to look at" });
  await expect(group.getByRole("radio")).toHaveText(["Overview", "Invoices", "Expenses", "Payments"]);
  await group.getByRole("radio", { name: "Overview" }).press("ArrowRight");
  await expect(group.getByRole("radio", { name: "Invoices" })).toBeChecked();
  await expect(page.getByRole("row").filter({ hasText: "Meera" })).toContainText("₹12,000");
  await group.getByRole("radio", { name: "Payments" }).click();
  await page.getByRole("button", { name: "Bank statement", exact: true }).click();
  await importStatement(page, [before.to + ",Incoming credit,3500.00,,Fixture-Unmatched"]);
  await group.getByRole("radio", { name: "Overview" }).click();
  await expect(
    page.getByText("Unmatched bank credit of ₹3,500. Invoice balances are unchanged."),
  ).toBeVisible();
  await expect(page.getByRole("button", { name: /Cash received: ₹7,500\./ })).toBeVisible();
  await expect(page.getByRole("button", { name: /Net billed before tax: ₹15,500\./ })).toBeVisible();
  await page.screenshot({ path: info.outputPath("money-mac.png"), animations: "disabled" });
  await page.getByRole("button", { name: /Still owed: ₹8,000\./ }).click();
  const sources = page.getByRole("dialog");
  await expect(sources.getByRole("row").filter({ hasText: "Meera" })).toContainText("₹4,500");
  await expect(sources.getByRole("row").filter({ hasText: "Asha" })).toContainText("₹3,500");
  await page.keyboard.press("Escape");
  const open = page.getByRole("region", { name: "Open invoices" });
  await open.getByRole("searchbox").fill("meera");
  await expect(open.getByText("Asha")).toHaveCount(0);
  await open.getByRole("button", { name: /Meera.*4,500/ }).click();
  const panel = page.getByRole("complementary", { name: "Details" });
  await expect(panel).toContainText("₹12,000");
  await expect(panel).toContainText("₹4,500");
  await panel.getByRole("button", { name: /UPI.*Fixture UPI.*7,500/ }).click();
  await expect(page).toHaveURL((url) => url.searchParams.get("panel") === "doc:" + receipt.id);
  expect(await call("money.summary")).toEqual(before);
  expect(await call("objects.get", { id: asha.id })).toMatchObject({
    state: "issued",
    fields: { balance: { minor: 350_000 } },
  });
});
