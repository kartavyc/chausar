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
    [plans.getByRole("button", { name: "Ink subscription" }), "doc:" + plan.id, "Ink refill"],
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
