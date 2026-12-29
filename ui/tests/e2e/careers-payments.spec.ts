import type { Page } from "@playwright/test";
import type { Candidate, Flag, Object as ObjectRecord, Summary } from "../../src/contracts";
import { KEYS, expect, type Stage } from "./fixtures";
import {
  amount,
  create,
  detail,
  identify,
  link,
  lodge,
  read,
  test,
  type Provider,
} from "./careers-payment-provider";

async function desk(app: Stage, page: Page, provider: Provider, recorded = amount) {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const ws = await app.workspace("Cedar placement desk");
  const call = <T = unknown>(op: string, input: object = {}) => app.call(op, input, ws) as Promise<T>;
  const person = await call<Candidate>("careers.candidate_create", {
    name: "Mira Example",
    phone: "+447700900081",
  });
  const { account, connect, entry } = await lodge(call, provider, person.id, recorded);
  const payments = page.getByRole("region", { name: "Payment records" });
  const row = payments.getByRole("group", { name: link, exact: true });
  const check = row.getByRole("button", { name: "Check with provider" });
  const open = async () => {
    await app.open(page, "/careers/people", ws);
    await page.getByRole("link", { name: person.name, exact: true }).click();
    await expect(payments).toBeVisible();
  };
  const attach = async (shown = "₹123.45") => {
    await payments.getByLabel("Payment reference").fill(link);
    await payments.getByRole("button", { name: "Find payment" }).click();
    await expect(payments).toContainText(shown);
    await payments.getByRole("button", { name: "Link this entry" }).click();
    await expect(row).toContainText("Unverified by provider");
  };
  const unresolved = async () => {
    await check.click();
    const message =
      provider.answer === "unpaid"
        ? "Payment pending"
        : provider.answer === "paid"
          ? /haven't verified|Reconnect the account/
          : "Current status unknown";
    await expect(row).toContainText(message);
    await expect(check).toBeEnabled();
  };
  const flags = async () =>
    (await call<Flag[]>("careers.flags")).filter((f) => f.kind === "money" && f.state === "open");
  const relations = async () => {
    const payment = await call<ObjectRecord>("objects.get", { id: entry.id, links: true });
    return (payment.links ?? [])
      .filter((l) => l.type === "candidate" && l.direction === "in")
      .map((l) => l.rel)
      .sort();
  };
  const books = async () => (await call<Summary>("money.summary")).received;
  return {
    row,
    ws,
    call,
    account,
    connect,
    person,
    entry,
    payments,
    check,
    open,
    attach,
    unresolved,
    flags,
    relations,
    books,
  };
}

test("return to a candidate, check again and keep one provider confirmation after restart", async ({
  fresh: app,
  page,
  provider,
}, info) => {
  const d = await desk(app, page, provider);
  await d.open();
  await d.attach();
  const before = await d.books();
  expect(before).toMatchObject({ INR: { ids: [d.entry.id], minor: amount.minor } });
  expect(provider.requests).toEqual([identify, create]);
  await d.unresolved();
  expect(await d.flags()).toMatchObject([{ candidate_id: d.person.id }]);
  expect(await d.relations()).toEqual(["payment"]);

  await page.goto("about:blank");
  provider.answer = "paid";
  await d.open();
  await expect(d.row).toContainText("Payment pending");
  await expect(d.row).toContainText("This entry is already in Money.");
  expect(provider.requests).toEqual([identify, create, read]);
  await d.check.click();
  await expect(d.row.getByText("Confirmed by provider", { exact: true })).toBeVisible();
  await expect(d.check).toHaveCount(0);
  await expect(d.payments.getByRole("status")).toHaveCount(0);
  expect(await d.flags()).toEqual([]);
  await expect.poll(d.relations).toEqual(["confirmed_payments", "payment"]);
  await page.goto("about:blank");
  await app.kill();
  provider.answer = "offline";
  await app.restart();
  await d.open();
  await expect(d.row.getByText("Confirmed by provider", { exact: true })).toBeVisible();
  await expect(d.check).toHaveCount(0);
  await d.payments.screenshot({ path: info.outputPath("provider-confirmed.png") });
  await d.payments.getByRole("button", { name: link }).click();
  await expect(page.getByRole("complementary")).toContainText("₹123.45");
  await expect.poll(d.relations).toEqual(["confirmed_payments", "payment"]);
  expect(await d.flags()).toEqual([]);
  expect(await d.books()).toEqual(before);
  expect(provider.requests).toEqual([identify, create, read, read, detail]);
  await expect(page.getByRole("complementary")).toContainText("pay_cedar");
  await page.keyboard.press("Escape");
  const refresh = d.row.getByRole("button", { name: "Refresh payment status" });
  await refresh.click();
  await expect(d.row).toContainText("The provider did not answer");
  await expect(d.row).toContainText("First confirmed");
  await expect.poll(d.relations).toEqual(["payment"]);
  expect(await d.flags()).toHaveLength(1);
  provider.answer = "unknown";
  await refresh.click();
  await expect(d.row).toContainText("look up this payment");
  provider.answer = "paid";
  await refresh.click();
  await expect(d.row).toContainText("Confirmed by provider");
  await expect.poll(d.relations).toEqual(["confirmed_payments", "payment"]);
  expect(await d.flags()).toEqual([]);
  expect(await d.books()).toEqual(before);
  expect(provider.requests.filter((r) => r === create)).toHaveLength(1);
});

test("a short payment, another currency and a replacement account cannot confirm a candidate", async ({
  fresh: app,
  page,
  provider,
}) => {
  const d = await desk(app, page, provider);
  await d.open();
  await d.attach();
  const before = await d.books();
  for (const answer of ["amount", "currency"] as const) {
    provider.answer = answer;
    await page.reload();
    await d.unresolved();
    // Mismatches show the same status. Observe each lookup at the provider
    // before changing its answer or replacing the account.
    const reads = answer === "amount" ? [read] : [read, read, detail];
    await expect.poll(() => provider.requests.slice()).toEqual([identify, create, ...reads]);
    await expect(d.check).toBeEnabled();
    expect(await d.relations()).toEqual(["payment"]);
    expect(await d.flags()).toMatchObject([{ candidate_id: d.person.id }]);
  }
  expect(provider.requests).toEqual([identify, create, read, read, detail]);
  await d.call("connections.remove", { id: d.account });
  await d.connect("fixture_birch");
  provider.answer = "paid";
  await page.reload();
  await d.unresolved();
  expect(provider.requests).toEqual([identify, create, read, read, detail, identify]);
  expect(await d.relations()).toEqual(["payment"]);
  expect(await d.flags()).toMatchObject([{ candidate_id: d.person.id }]);
  expect(await d.books()).toEqual(before);
});

for (const [difference, recorded, shown] of [
  ["amount", { ...amount, minor: 12346 }, "₹123.46"],
  ["currency", { ...amount, currency: "USD" }, "$123.45"],
] as const) {
  test(`a different ${difference} in the books stops the check before any lookup`, async ({
    fresh: app,
    page,
    provider,
  }) => {
    const d = await desk(app, page, provider, recorded);
    provider.answer = "paid";
    await d.open();
    await d.attach(shown);
    await d.unresolved();
    expect(await d.flags()).toMatchObject([{ candidate_id: d.person.id }]);
    expect(await d.relations()).toEqual(["payment"]);
    expect(provider.requests).toEqual([identify, create]);
  });
}

test("a provider confirmation made before manual linking appears on the candidate", async ({
  fresh: app,
  page,
  provider,
}) => {
  const d = await desk(app, page, provider);
  await d.open();
  provider.answer = "paid";
  expect(
    await d.call("careers.payment_check", { candidate_id: d.person.id, payment_id: d.entry.id }),
  ).toMatchObject({ confirmed: true });
  await expect.poll(d.relations).toEqual(["confirmed_payments"]);
  await expect(d.row.getByText("Confirmed by provider", { exact: true })).toBeVisible();
  await expect(d.payments.getByRole("button", { name: link })).toHaveCount(1);
  await expect(d.check).toHaveCount(0);
  expect(provider.requests).toEqual([identify, create, read, detail]);
  provider.answer = "reversed";
  await d.row.getByRole("button", { name: "Refresh payment status" }).click();
  await expect(d.row).toContainText("Payment reversed");
  await expect.poll(d.relations).toEqual([]);
  await page.reload();
  await expect(d.row).toContainText("pay_cedar");
  await expect(d.row).toContainText("Payment reversed");
  expect(provider.requests).toEqual([identify, create, read, detail, read, detail]);
});

test("Today keeps a note separate from provider evidence and opens the exact payment for a fresh check", async ({
  fresh: app,
  page,
  provider,
}) => {
  const d = await desk(app, page, provider);
  const ask = { candidate_id: d.person.id, payment_id: d.entry.id };
  await d.call("careers.payment_check", ask);
  await app.open(page, "/careers", d.ws);
  const row = page.getByRole("group", { name: link, exact: true });
  await expect(row).toContainText("Payment pending");
  await page.getByRole("button", { name: "Add a note", exact: true }).click();
  await expect(page.getByText(/Only the payment provider can confirm payment/)).toBeVisible();
  await page.getByLabel("What you decided").fill("Customer says they paid.");
  await page.getByRole("button", { name: "Save note and close reminder" }).click();
  await expect(row).toHaveCount(0);
  expect(await d.call("careers.payment_reviews", ask)).toMatchObject([{ status: "pending", flag_id: null }]);
  expect(provider.requests).toEqual([identify, create, read]);

  await d.call("careers.payment_check", ask);
  await expect(row).toContainText("Payment pending");
  provider.answer = "paid";
  await row.getByRole("button", { name: "Check with provider" }).click();
  await expect(row).toHaveCount(0);
  expect(await d.flags()).toHaveLength(0);
  expect(await d.call("careers.payment_reviews", ask)).toMatchObject([
    { status: "confirmed", provider_payment_id: "pay_cedar" },
  ]);
  expect(provider.requests).toEqual([identify, create, read, read, read, detail]);
});
