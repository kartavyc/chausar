import type { Object as Obj } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";

async function setup(app: Stage) {
  const ws = await app.workspace("Cedar signs");
  const call = (op: string, input: unknown = {}) => app.call(op, input, ws);
  const create = async (type: string, fields: Obj["fields"]) =>
    (await call("objects.create", { type, fields })) as Obj;
  const buyer = await create("customer", { name: "Asha Bakery" });
  const other = await create("customer", { name: "River Foods" });
  const sale = await create("opportunity", { title: "Fair stall", source: "Market day", customer: buyer.id });
  const all = async (type: string) => ((await call("objects.query", { type })) as { rows: Obj[] }).rows;
  return { ws, call, buyer, other, sale, all };
}

for (const hi of [false, true]) {
  test(`${hi ? "Hindi" : "English"}: correct a selected opportunity's quote and collect its invoice in two payments`, async ({
    page,
    fresh: app,
  }) => {
    test.setTimeout(60_000);
    const fixture = await setup(app);
    const { ws, call, all } = fixture;
    let { buyer, sale } = fixture;
    await call("money.expense_record", { description: "Flyers", category: "marketing", amount_minor: 5000 });
    if (hi)
      await page.addInitScript(() =>
        localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })),
      );
    if (hi) {
      const lead = (await call("objects.create", {
        type: "lead",
        state: "qualified",
        fields: { name: "Neel Textiles", source: "referral" },
      })) as Obj;
      await app.open(page, "/customers?state=lead&panel=entry:" + lead.id, ws);
      await page.getByRole("button", { name: "ग्राहक बनाएँ", exact: true }).click();
      await page.getByRole("dialog").getByRole("button", { name: "ग्राहक बनाएँ", exact: true }).click();
      const links = page.getByRole("region", { name: "इनसे जुड़ा" });
      await links.getByRole("button", { name: "Neel Textiles" }).click();
      buyer = (await all("customer")).find((o) => o.title === "Neel Textiles")!;
      expect(await call("objects.get", { id: lead.id, links: true })).toMatchObject({
        state: "converted",
        links: expect.arrayContaining([expect.objectContaining({ rel: "converted_to", id: buyer.id })]),
      });
    } else await app.open(page, "/records?type=opportunity&panel=entry:" + sale.id, ws);
    const panel = page.getByRole("complementary", { name: hi ? "विवरण" : "Details" });
    const button = (en: string, hindi: string) =>
      panel.getByRole("button", { name: hi ? hindi : en, exact: true });
    await button("Write an offer", "प्रस्ताव लिखें").click();
    const form = page.getByRole("dialog", { name: hi ? "प्रस्ताव लिखें" : "Write an offer" });
    await expect(form).toContainText(buyer.title);
    if (hi) {
      await form.getByRole("button", { name: "बिक्री का मौका जोड़ें" }).click();
      const add = page.getByRole("dialog", { name: "बिक्री का मौका जोड़ें" });
      await add.getByLabel("उन्होंने क्या माँगा है?").fill("Fair stall");
      await add.getByLabel("उन्हें आपके बारे में कैसे पता चला?").fill("Market day");
      await add.getByRole("button", { name: "सहेजकर चुनें" }).click();
      await expect(add).toBeHidden();
      sale = (await all("opportunity")).find((o) => o.fields.customer === buyer.id)!;
      expect(sale.fields.source).toBe("Market day");
    }
    await expect(form.getByRole("combobox")).toContainText("Fair stall · Market day");
    await page.reload();
    await expect(form.getByRole("combobox")).toContainText("Fair stall · Market day");
    await form.getByLabel(hi ? "विवरण" : "Description").fill("Sign boards");
    const price = hi ? "एक का दाम" : "Price of one";
    await form.getByLabel(price).fill("1000");
    const save = hi ? "प्रस्ताव सहेजें" : "Save offer";
    await form.getByRole("button", { name: save }).click();
    await button("Mark as sent", "भेजा गया दर्ज करें").click();
    await button("Change it", "बदलें").click();
    const edit = page.getByRole("dialog", { name: hi ? "प्रस्ताव सुधारें" : "Correct the offer" });
    await expect(edit.getByLabel(price)).toHaveValue("1000");
    await expect(edit.getByRole("combobox")).toContainText("Fair stall · Market day");
    await edit.getByLabel(price).fill("1200");
    await edit.getByRole("button", { name: save }).click();
    await expect(edit).toBeHidden();
    await expect(panel).toContainText("₹1,200");
    const offers = await all("offer");
    expect(offers).toMatchObject([
      { state: "draft", fields: { customer: buyer.id, opportunity: sale.id, total: { minor: 120000 } } },
    ]);
    await button("They said yes", "उन्होंने हाँ कहा").click();
    await page.getByRole("button", { name: hi ? "हाँ, ऑर्डर बनाएँ" : "Yes, make the order" }).click();
    await button("Write the invoice", "बिल लिखें").click();
    const issue = hi ? "जारी करें" : "Issue";
    await button("Issue", "जारी करें").click();
    await page.getByRole("dialog").getByRole("button", { name: issue, exact: true }).click();
    const pay = button("Record a payment", "भुगतान दर्ज करें");
    await expect(pay).toBeVisible();
    expect(await call("money.customer_economics")).toMatchObject({
      won: { n: 1 },
      first_paid: { n: 0 },
      cost_per_customer: { INR: 5000 },
    });
    expect(await call("money.summary")).toMatchObject({ received: {}, billed: { INR: { minor: 120000 } } });
    const dialog = page.getByRole("dialog", { name: hi ? "भुगतान दर्ज करें" : "Record a payment" });
    const record = dialog.getByRole("button", { name: hi ? "भुगतान दर्ज करें" : "Record payment", exact: true });
    const amount = dialog.getByLabel(hi ? "मिली रकम" : "Amount received");
    await pay.click();
    await amount.fill("400");
    await record.click();
    await expect(panel).toContainText(hi ? "आंशिक भुगतान" : "Partly paid");
    await expect(panel).toContainText("₹800");
    await app.kill();
    await app.restart();
    await page.reload();
    await expect(panel).toContainText("Fair stall · Market day");
    await expect(panel).toContainText(buyer.title);
    await pay.click();
    await expect(amount).toHaveValue("800");
    await amount.fill("801");
    await expect(record).toHaveAttribute("aria-disabled", "true");
    await amount.fill("800");
    await record.click();
    await expect(panel.getByText(hi ? "भुगतान हो गया" : "Paid", { exact: true }).first()).toBeVisible();
    await expect(pay).toHaveCount(0);
    await expect(panel).toContainText("₹0");
    const orders = await all("order");
    expect(orders).toMatchObject([{ fields: { customer: buyer.id, offer: offers[0]!.id } }]);
    expect(await all("invoice")).toMatchObject([
      { state: "paid", fields: { order: orders[0]!.id, customer: buyer.id, balance: { minor: 0 } } },
    ]);
    expect(await all("payment")).toHaveLength(2);
    expect(await call("money.summary")).toMatchObject({
      received: { INR: { minor: 120000 } },
      expenses: { INR: { minor: 5000 } },
      profit: { INR: { minor: 115000 } },
    });
    await panel
      .getByRole("region", { name: hi ? "मिल चुके भुगतान" : "Cleared payments" })
      .getByRole("button", { name: /₹800/ })
      .click();
    await expect(page).toHaveURL((url) => !!url.searchParams.get("panel")?.startsWith("doc:"));
    await expect(panel).toContainText("Fair stall · Market day");
    await expect(panel).toContainText(buyer.title);
    await page.goto(app.url + "/money?tab=customers");
    await expect(
      page.getByRole("button", {
        name: hi ? /पहली बार भुगतान करने वाले ग्राहक: 1/ : /Customers who paid for the first time: 1/,
      }),
    ).toBeVisible();
    await expect(
      page.getByRole("button", { name: hi ? /रिफ़ंड घटाकर मिली रकम: ₹1,200/ : /Cash after refunds: ₹1,200/ }),
    ).toBeVisible();
  });
}

test("changing customer clears the selected opportunity and a stale link never falls back silently", async ({
  page,
  app,
}) => {
  const { ws, call, buyer, other, sale, all } = await setup(app);
  await app.open(page, "/customers?panel=customer:" + buyer.id, ws);
  await page.getByRole("button", { name: "Write an offer", exact: true }).click();
  const form = page.getByRole("dialog", { name: "Write an offer" });
  const pick = form.getByRole("combobox", { name: /Sales opportunity/ });
  await pick.click();
  await page.getByRole("option", { name: /Fair stall/ }).click();
  await form.getByLabel("Description").fill("Window display");
  await form.getByLabel("Price of one").fill("300");
  await call("objects.update", { id: sale.id, fields: { customer: other.id } });
  await expect(form).toContainText("This opportunity changed or is unavailable.");
  const save = form.getByRole("button", { name: "Save offer" });
  await expect(save).toHaveAttribute("aria-disabled", "true");
  expect(await all("offer")).toHaveLength(0);
  await form.getByRole("button", { name: "Choose another customer" }).click();
  await form.getByRole("combobox", { name: "Customer" }).click();
  await page.getByRole("option", { name: "River Foods" }).click();
  await expect(pick).toContainText("Continue without an opportunity");
  await expect(page).toHaveURL(
    (url) => url.searchParams.get("offerFor") === other.id && !url.searchParams.has("opportunity"),
  );
  await form.getByRole("button", { name: "Choose another customer" }).click();
  await form.getByRole("combobox", { name: "Customer" }).click();
  await page.getByRole("option", { name: "Asha Bakery" }).click();
  await expect(form).toContainText("No open opportunities for this customer.");
  await save.click();
  await expect(form).toBeHidden();
  const offers = await all("offer");
  expect(offers).toMatchObject([{ fields: { customer: buyer.id } }]);
  expect(offers[0]!.fields.opportunity ?? null).toBeNull();
});

test("a competing quote edit leaves the local correction visible and the saved revision intact", async ({
  app,
  page,
}) => {
  const { ws, call, buyer, sale, all } = await setup(app);
  const original = {
    customer: buyer.id,
    opportunity: sale.id,
    currency: "USD",
    tax_treatment: "single",
    terms: "On delivery",
    valid_until: "2099-01-01",
    lines: [{ description: "Stall sign", unit_minor: 50000, code: "091", tax_bps: 500, discount_bps: 250 }],
  };
  const offer = (await call("money.offer_save", original)) as Obj;
  await app.open(page, "/money?tab=offers&panel=doc:" + offer.id, ws);
  const edit = page.getByRole("button", { name: "Correct the offer" });
  await edit.click();
  const form = page.getByRole("dialog", { name: "Correct the offer" });
  const price = form.getByLabel("Price of one");
  await price.fill("550");
  const changed = (await call("money.offer_save", {
    ...original,
    id: offer.id,
    version: offer.version,
    terms: "Pay in seven days",
  })) as Obj;
  await form.getByRole("button", { name: "Save offer" }).click();
  await expect(form.getByRole("alert")).toContainText("changed since you opened it");
  await expect(price).toHaveValue("550");
  expect(await all("offer")).toMatchObject([
    { id: offer.id, version: changed.version, fields: { terms: "Pay in seven days", opportunity: sale.id } },
  ]);
  await form.getByRole("button", { name: "Cancel" }).click();
  await edit.click();
  await price.fill("550");
  await form.getByRole("button", { name: "Save offer" }).click();
  await expect(form).toBeHidden();
  expect(await all("offer")).toMatchObject([
    {
      id: offer.id,
      fields: {
        ...original,
        terms: "Pay in seven days",
        lines: [{ ...original.lines[0], unit_minor: 55000 }],
      },
    },
  ]);
});
