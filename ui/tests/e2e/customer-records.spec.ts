import type { Object as Obj } from "@/contracts";
import { expect, test } from "./fixtures";

test("one customer's sources, agreements and payments open the exact records", async ({ page, app }) => {
  const ws = await app.workspace("Fable Press");
  const save = (op: string, input: unknown) => app.call(op, input, ws) as Promise<Obj>;
  const name = "Lantern Print";
  const a = await save("objects.create", {
    type: "customer",
    fields: { name, tags: ["print", "local"] },
    source: "import:csv",
  });
  const b = await save("objects.create", { type: "customer", fields: { name } });
  const lead = await save("objects.create", {
    type: "lead",
    fields: { name, source: "referral", company: "Paper Studio", notes: "Blue ink samples" },
    state: "converted",
    links: [{ rel: "converted_to", to: a.id }],
  });
  await save("objects.create", {
    type: "lead",
    fields: { name, source: "website" },
    links: [{ rel: "converted_to", to: b.id }],
  });
  const contract = await save("objects.create", {
    type: "contract",
    fields: { customer: a.id, title: "Binding agreement", value: { minor: 730000, currency: "INR" } },
    state: "signed",
  });
  await save("objects.create", { type: "contract", fields: { customer: b.id, title: "Other agreement" } });
  const plan = await save("money.recurring_save", {
    customer: a.id,
    title: "Ink subscription",
    every: "quarter",
    starts_on: "2026-05-01",
    lines: [{ description: "Ink refill", qty: 1, unit_minor: 25000 }],
  });
  const paid = await save("money.payment_record", {
    customer: a.id,
    amount_minor: 12345,
    method: "upi",
    received_on: "2026-05-03",
    reference: "Receipt P-42",
  });
  await save("money.payment_record", {
    customer: a.id,
    amount_minor: 42000,
    method: "cheque",
    reference: "Cheque C-3",
  });
  const other = await save("money.payment_record", {
    customer: b.id,
    amount_minor: 99999,
    reference: "Other receipt",
  });
  await app.call("objects.link", { from: a.id, rel: "related", to: other.id }, ws);
  await save("money.payment_record", { customer: lead.id, amount_minor: 89000, reference: "Lead receipt" });

  await app.open(page, "/customers?panel=customer:" + a.id, ws);
  const panel = page.getByRole("complementary", { name: "Details" });
  await expect(panel).toContainText("print, local");
  const leads = panel.getByRole("region", { name: "Linked leads and sources" });
  await expect(leads).toContainText("Referral · Paper Studio");
  await expect(leads).toContainText("Converted");
  await expect(leads).not.toContainText("Website");
  const contracts = panel.getByRole("region", { name: "Contracts" });
  await expect(contracts).toContainText("Signed");
  await expect(contracts).toContainText("₹7,300");
  await expect(contracts).not.toContainText("Other agreement");
  const plans = panel.getByRole("region", { name: "Repeating bills" });
  await expect(plans).toContainText("Every three months");
  await expect(plans).toContainText("₹250");
  const payments = panel.getByRole("region", { name: "Payment records" });
  await expect(payments.getByRole("button")).toHaveCount(2);
  await expect(payments).toContainText("Cleared");
  await expect(payments).toContainText("₹123.45");
  await expect(payments).toContainText("3 May 2026");
  await expect(payments).toContainText("Waiting to clear");
  await expect(payments).not.toContainText(/Other receipt|Lead receipt|₹7,300|₹250/);

  for (const [button, target, detail] of [
    [leads.getByRole("button", { name }), "entry:" + lead.id, "Blue ink samples"],
    [contracts.getByRole("button", { name: "Binding agreement" }), "entry:" + contract.id, "₹7,300"],
    [plans.getByRole("button", { name: /^Ink subscription(?: |$)/ }), "doc:" + plan.id, "Ink refill"],
    [payments.getByRole("button", { name: "Receipt P-42" }), "doc:" + paid.id, "Reference"],
    [
      panel.getByRole("button", { name: "Customer record and sources" }),
      "entry:" + a.id,
      "a file that was brought in",
    ],
  ] as const) {
    await button.click();
    await expect(page).toHaveURL((url) => url.searchParams.get("panel") === target);
    await expect(panel).toContainText(detail);
    await page.goBack();
    await expect(panel).toContainText("Receipt P-42");
  }
  await app.call("objects.unlink", { from: lead.id, rel: "converted_to", to: a.id }, ws);
  await expect(leads).toContainText("No linked leads to show.");
});

test("on a narrow Hindi screen an invoice is not a payment, and a linked lead may lack a source", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Fable Bindery");
  const lead = (await app.call("objects.create", { type: "lead", fields: { name: "Maple Ink" } }, ws)) as Obj;
  const a = (await app.call(
    "objects.create",
    { type: "customer", fields: { name: "Maple Ink" }, links: [{ rel: "lead", to: lead.id }] },
    ws,
  )) as Obj;
  await app.call(
    "money.invoice_create",
    { customer: a.id, lines: [{ description: "Paper", qty: 1, unit_minor: 80700 }] },
    ws,
  );
  await page.setViewportSize({ width: 360, height: 740 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, "/customers?panel=customer:" + a.id, ws);
  const panel = page.getByRole("dialog");
  await expect(panel).toContainText("स्रोत दर्ज नहीं है");
  await expect(panel).toContainText("कोई अनुबंध दर्ज नहीं है");
  await expect(panel).toContainText("अभी कोई दोहराया जाने वाला बिल नहीं");
  const payments = panel.getByRole("region", { name: "भुगतान के रिकॉर्ड" });
  await expect(payments).toContainText("कोई भुगतान दर्ज नहीं है");
  await expect(panel).toContainText("₹807");
  await app.call(
    "money.payment_record",
    { customer: a.id, method: "cheque", amount_minor: 29001, reference: "Q".repeat(70) },
    ws,
  );
  await expect(payments).toContainText("क्लियर होना बाकी");
  await expect(payments).toContainText("₹290.01");
  await expect(payments).not.toContainText("₹807");
  expect(await payments.evaluate((el) => el.scrollWidth <= el.clientWidth + 8)).toBe(true);
});

test("an older payment stays reachable and a reversed entry keeps its state", async ({ page, app }) => {
  const ws = await app.workspace("Maple Bindery");
  const customer = (
    (await app.call("objects.create", { type: "customer", fields: { name: "Copper Paper" } }, ws)) as Obj
  ).id;
  for (let day = 1; day <= 6; day++) {
    const payment = (await app.call(
      "money.payment_record",
      {
        customer,
        amount_minor: 2300,
        reference: `P-${day}`,
        received_on: `2026-03-0${day}`,
      },
      ws,
    )) as Obj;
    if (day === 1)
      await app.call("money.payment_step", { id: payment.id, event: "reverse", reason: "Duplicate" }, ws);
  }
  await app.open(page, "/customers?panel=customer:" + customer, ws);
  const payments = page.getByRole("region", { name: "Payment records" });
  await expect(payments).toContainText("P-6");
  await expect(payments).not.toContainText("P-1");
  await payments.getByRole("button", { name: "Next" }).click();
  await expect(payments).toContainText("P-1");
  await expect(payments).toContainText("Taken back");
  await expect(payments).not.toContainText("Cleared");
  await payments.getByRole("button", { name: "Previous" }).click();
  await expect(payments).toContainText("P-6");
  await page.getByRole("radio", { name: "Leads", exact: true }).click();
  await page.getByRole("link", { name: "Lead records" }).click();
  await expect(page).toHaveURL(/records\?type=lead/);
});

test("a paired viewer keeps the existing customer panel without the owner’s records", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Paper Fold");
  const customer = (
    (await app.call(
      "objects.create",
      { type: "customer", fields: { name: "Tern Press", city: "Leaf Village", tags: ["local"] } },
      ws,
    )) as Obj
  ).id;
  await app.call("money.payment_record", { customer, amount_minor: 42000, reference: "Receipt T-9" }, ws);
  const { code } = (await app.call("devices.pair_start", { role: "viewer", workspaces: [ws] })) as {
    code: string;
  };
  const response = await page.request.post(app.url + "/api/pair", { data: { code, name: "Team tablet" } });
  const { ok } = (await response.json()) as { ok: { token: string } };
  await page.goto(app.url + "/#token=" + ok.token);
  await expect(page.locator("main").first()).toBeVisible();
  await page.goto(app.url + "/customers?panel=customer:" + customer);
  const panel = page.getByRole("complementary", { name: "Details" });
  await expect(panel).toContainText("Leaf Village");
  await expect(panel).not.toContainText(
    /Payment records|Receipt T-9|Customer record and sources|Linked leads|Edit tags|Change status|local/,
  );
  await expect(page.getByRole("radio", { name: "Leads", exact: true })).toHaveCount(0);
  await expect(page.getByPlaceholder("Filter by tag")).toHaveCount(0);
});

test("edit a customer's repeating bill without changing its currency or other line terms", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Heron Press");
  const customer = (await app.call(
    "objects.create",
    { type: "customer", fields: { name: "Clay Books" } },
    ws,
  )) as Obj;
  const original = {
    customer: customer.id,
    title: "Paper delivery",
    every: "month",
    currency: "USD",
    starts_on: "2099-01-31",
    ends_on: "2099-12-31",
    day: 31,
    due_days: 14,
    tax_treatment: "single",
    lines: [
      { description: "Art paper", qty: 2, unit_minor: 10000, discount_bps: 500, tax_bps: 300, code: "P1" },
    ],
  };
  const plan = (await app.call("money.recurring_save", original, ws)) as Obj;
  await app.open(page, `/customers?panel=customer:${customer.id}`, ws);
  const plans = page.getByRole("region", { name: "Repeating bills" });
  await plans.getByRole("button", { name: "Edit terms for Paper delivery" }).click();
  const dialog = page.getByRole("dialog", { name: "Edit repeating bill" });
  const save = dialog.getByRole("button", { name: "Save changes" });
  const price = dialog.getByLabel("Price of one in USD");
  await expect(price).toHaveValue("100.00");
  await expect(save).toBeDisabled();
  await price.fill("₹105.29");
  await expect(save).toBeDisabled();
  await price.fill("105.29");
  await dialog.getByLabel("Day of the month").fill("32");
  await expect(save).toBeDisabled();
  await dialog.getByLabel("Day of the month").fill("15");
  await dialog.getByLabel("End date").fill("2098-12-31");
  await expect(save).toBeDisabled();
  await dialog.getByLabel("End date").fill("");
  await dialog.getByLabel("Start date").fill("2099-02-15");
  await dialog.getByLabel("Name of the plan").fill("Quarterly paper delivery");
  await dialog.getByRole("combobox", { name: "How often" }).click();
  await page.getByRole("option", { name: "Every three months" }).click();
  await save.click();
  await expect(dialog).toHaveCount(0);
  await expect(plans.getByRole("button", { name: "Quarterly paper delivery", exact: true })).toBeVisible();
  await expect(plans).toContainText("Every three months");

  const saved = (await app.call("objects.get", { id: plan.id }, ws)) as Obj;
  expect(saved.version).toBeGreaterThan(plan.version);
  const { ends_on, ...continuing } = original;
  expect(plan.fields.ends_on).toBe(ends_on);
  expect(saved.fields).not.toHaveProperty("ends_on");
  expect(saved.fields).toMatchObject({
    ...continuing,
    title: "Quarterly paper delivery",
    every: "quarter",
    day: 15,
    starts_on: "2099-02-15",
    lines: [{ ...original.lines[0], unit_minor: 10529 }],
  });
  await page.reload();
  await plans.getByRole("button", { name: "Edit terms for Quarterly paper delivery" }).click();
  await expect(price).toHaveValue("105.29");
  await expect(dialog.getByLabel("End date")).toHaveValue("");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(plans.getByRole("button", { name: "Edit terms for Quarterly paper delivery" })).toBeFocused();
});

test("a narrow Hindi customer panel keeps the draft after a save conflict", async ({ page, app }) => {
  const ws = await app.workspace("Fable Paper");
  const customer = (await app.call(
    "objects.create",
    { type: "customer", fields: { name: "Aster Paper" } },
    ws,
  )) as Obj;
  const original = {
    customer: customer.id,
    title: "Paper plan",
    every: "month",
    starts_on: "2099-03-15",
    lines: [{ description: "Ream", unit_minor: 50000 }],
  };
  const plan = (await app.call("money.recurring_save", original, ws)) as Obj;
  let hideUpdates = false;
  await page.routeWebSocket("**/rpc", (socket) => {
    const host = socket.connectToServer();
    host.onMessage((message) => {
      const topic = JSON.parse(message.toString()).event?.topic;
      if (hideUpdates && (topic === "objects" || topic === "money")) return;
      socket.send(message);
    });
  });
  await page.setViewportSize({ width: 360, height: 740 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await app.open(page, `/customers?panel=customer:${customer.id}`, ws);
  await page.getByRole("button", { name: "Paper plan की शर्तें बदलें" }).click();
  const dialog = page.getByRole("dialog", { name: "दोहराए जाने वाले बिल की शर्तें बदलें" });
  const price = dialog.getByLabel("एक इकाई का दाम (INR)");
  const save = dialog.getByRole("button", { name: "बदलाव सहेजें" });
  await price.fill("650.55");
  await expect(save).toBeEnabled();
  // Lose the other window's update notification so the version check happens when saving.
  hideUpdates = true;
  const changed = (await app.call(
    "money.recurring_save",
    {
      ...original,
      id: plan.id,
      version: plan.version,
      lines: [{ description: "Ream", unit_minor: 52500 }],
    },
    ws,
  )) as Obj;

  await save.click();
  await expect(dialog.getByRole("alert")).toContainText("आपके बदलाव करते समय यह बिल बदल गया।");
  await expect(price).toHaveValue("650.55");
  await expect(save).toBeDisabled();
  expect(await app.call("objects.get", { id: plan.id }, ws)).toMatchObject({ version: changed.version });
  hideUpdates = false;
  await dialog.getByRole("button", { name: "दर्ज शर्तें फिर से खोलें" }).click();
  await expect(price).toHaveValue("525.00");
  await expect(save).toBeDisabled();

  await app.call("money.recurring_step", { id: plan.id, version: changed.version, event: "end" }, ws);
  await expect(dialog.getByRole("alert")).toContainText("अब बदलाव के लिए उपलब्ध नहीं है।");
  await expect(save).toBeDisabled();
  await dialog.getByRole("button", { name: "रद्द करें" }).click();
  await expect(page.getByRole("button", { name: "Paper plan की शर्तें बदलें" })).toHaveCount(0);
});

test("Customers opens the exact buyer and shows only the remaining invoice balance at narrow widths", async ({
  page,
  app,
}) => {
  const ws = await app.workspace("Two print shops");
  const make = (op: string, input: unknown) => app.call(op, input, ws) as Promise<Obj>;
  const name = "Meera Neighbourhood Printing and Stationery Studio";
  const buyer = await make("objects.create", {
    type: "customer",
    fields: { name, city: "Pune", phone: "+919800000942" },
  });
  const other = await make("objects.create", {
    type: "customer",
    fields: { name, city: "Nashik", phone: "+919800000261" },
  });
  const invoice = async (customer: string, amount: number) => {
    const draft = await make("money.invoice_create", {
      customer,
      lines: [{ description: "Print proofs", qty: 1, unit_minor: amount }],
    });
    return make("money.invoice_issue", { id: draft.id, issue_date: "2026-11-01" });
  };
  const first = await invoice(buyer.id, 1200000);
  await invoice(other.id, 350000);
  await make("money.payment_record", {
    invoice: first.id,
    amount_minor: 750000,
    method: "bank_transfer",
    received_on: "2026-11-03",
  });
  await make("money.payment_record", {
    customer: buyer.id,
    amount_minor: 450000,
    method: "cheque",
    reference: "Awaiting clearance",
  });
  await page.setViewportSize({ width: 320, height: 780 });
  await app.open(page, "/customers", ws);
  const table = page.getByRole("table", { name: "Customers" });
  const pune = table.getByRole("row", { name: /Pune/ });
  const nashik = table.getByRole("row", { name: /Nashik/ });
  await expect(pune).toContainText("₹4,500");
  await expect(pune).not.toContainText("₹3,500");
  await expect(nashik).toContainText("₹3,500");
  expect(
    await table.evaluate(
      (el) => el.scrollWidth <= el.clientWidth && el.getBoundingClientRect().right <= window.innerWidth,
    ),
  ).toBe(true);
  const buttons = table.locator("tbody").getByRole("button");
  await buttons.first().focus();
  await page.keyboard.press("ArrowDown");
  await expect(buttons.nth(1)).toBeFocused();
  await pune.getByRole("button").press("Enter");
  const panel = page.getByRole("dialog", { name: "Details" });
  await expect(panel).toContainText("+91 98000 00942");
  await expect(panel).not.toContainText("₹3,500");
  const balance = panel.getByRole("region", { name: "Still owed" });
  await expect(balance).toContainText("₹4,500");
  await expect(panel).toContainText("Last follow-up attempt");
  await balance.getByText("1 open invoice").click();
  const bill = balance.getByRole("button", { name: String(first.fields.number) });
  await expect(bill).toContainText("8 Nov 2026");
  await bill.click();
  await expect(page).toHaveURL((url) => url.searchParams.get("panel") === "invoice:" + first.id);
  await expect(panel).toContainText("₹12,000");
  await expect(panel).toContainText("₹4,500");
});

test("More tables leads back to the same customer form and keeps custom fields", async ({ page, app }) => {
  const ws = await app.workspace("Pine Press");
  await app.open(page, "/customers", ws);
  const main = page.getByRole("main");
  await expect(main.getByRole("button", { name: "Add a customer" })).toHaveCount(1);
  await main.getByRole("link", { name: "More tables" }).click();
  await expect(main.getByRole("link", { name: "Client files" })).toBeVisible();
  await main.getByRole("searchbox", { name: "Find a table" }).fill("customer");
  await main.getByRole("link", { name: "Customer fields and views" }).click();
  await main.getByRole("button", { name: "Add a field", exact: true }).click();
  const field = page.getByRole("dialog", { name: "Add a field to customer" });
  await field.getByLabel("What it is called").fill("Branch name");
  await field.getByRole("button", { name: "Add field" }).click();
  await expect(field).toBeHidden();
  await main.getByRole("link", { name: "Add a customer" }).click();
  await expect(page).toHaveURL((url) => url.pathname === "/customers");
  const form = page.getByRole("dialog", { name: "Add a customer" });
  await form.getByLabel("Name", { exact: true }).fill("Kite Paper");
  await form.getByLabel("Branch name").fill("East");
  await form.getByRole("button", { name: "Add", exact: true }).click();
  await expect(page.getByRole("complementary", { name: "Details" })).toContainText("Kite Paper");
  await expect(main.getByText("1 customer", { exact: true })).toBeVisible();
  expect(await app.call("objects.query", { type: "customer" }, ws)).toMatchObject({
    total: 1,
    rows: [{ fields: { name: "Kite Paper", branch_name: "East" } }],
  });
});
