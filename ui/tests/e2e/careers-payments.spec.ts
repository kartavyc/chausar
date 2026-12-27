import { createServer } from "node:http";
import type { Page } from "@playwright/test";
import type { Candidate, ConnectStep, Flag, Object as ObjectRecord, Summary } from "../../src/contracts";
import { KEYS, expect, test as base, type Stage } from "./fixtures";
import { listenLocal } from "./loopback";

// One fictional Razorpay link on this computer. Only the provider's answer changes between checks.
const amount = { minor: 12345, currency: "INR" };
const link = "plink_cedar";
const path = "/v1/payment_links";
const identify = `GET ${path}?count=1`;
const read = `GET ${path}/${link}`;
const create = `POST ${path}`;
type Provider = {
  url: string;
  requests: string[];
  answer: "unpaid" | "paid" | "amount" | "currency" | "offline";
};

const test = base.extend<{ provider: Provider }>({
  // oxlint-disable-next-line no-empty-pattern
  provider: async ({}, give) => {
    const provider: Provider = { url: "", requests: [], answer: "unpaid" };
    let made: { amount: number; currency: string; notes: unknown } | undefined;
    const server = createServer(async (req, res) => {
      res.setHeader("content-type", "application/json");
      const request = `${req.method} ${req.url}`;
      provider.requests.push(request);
      if (request === identify) return res.end('{"payment_links":[]}');
      if (request === create) {
        let body = "";
        for await (const chunk of req) body += chunk;
        made = JSON.parse(body);
        return res.end(JSON.stringify({ id: link, short_url: provider.url + "/pay", status: "created" }));
      }
      if (request !== read || !made || provider.answer === "offline") {
        res.statusCode = 503;
        return res.end("{}");
      }
      const paid = provider.answer !== "unpaid";
      const received = provider.answer === "amount" ? made.amount - 1 : made.amount;
      res.end(
        JSON.stringify({
          id: link,
          notes: made.notes,
          currency: provider.answer === "currency" ? "USD" : made.currency,
          amount: made.amount,
          amount_paid: paid ? received : 0,
          status: paid ? "paid" : "created",
          payments: paid ? [{ payment_id: "pay_cedar", status: "captured", amount: received }] : null,
        }),
      );
    });
    provider.url = "http://127.0.0.1:" + (await listenLocal(server, 0));
    try {
      await give(provider);
    } finally {
      server.close();
    }
  },
});

async function desk(app: Stage, page: Page, provider: Provider, recorded = amount) {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const ws = await app.workspace("Cedar placement desk");
  const call = <T = unknown>(op: string, input: object = {}) => app.call(op, input, ws) as Promise<T>;
  async function connect(key_id: string) {
    const config = { base_url: provider.url };
    const { connection_id } = await call<ConnectStep>("connections.start", { connector: "razorpay", config });
    // Check the destination before giving the adapter even the invented form values.
    expect(await call("connections.list")).toContainEqual(
      expect.objectContaining({ id: connection_id, config }),
    );
    const done = await call("connections.finish", {
      connection_id,
      values: { key_id, key_secret: "loopback-only" },
    });
    expect(done).toMatchObject({ connection: { state: "ready", account: { id: key_id } } });
    return connection_id;
  }
  const account = await connect("fixture_cedar");
  const person = await call<Candidate>("careers.candidate_create", {
    name: "Mira Example",
    phone: "+447700900081",
  });
  expect(
    await call("razorpay.create_link", {
      amount,
      description: "Fictional job search",
      reference: person.id,
      key: "cedar-search",
      connection_id: account,
    }),
  ).toMatchObject({ id: link, account: "fixture_cedar" });
  const entry = await call<{ id: string }>("money.payment_record", {
    method: "payment_link",
    reference: link,
    amount_minor: recorded.minor,
    currency: recorded.currency,
  });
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
    await expect(row.getByRole("status")).toContainText("haven't verified");
    await expect(row).toContainText("Unverified by provider");
    await expect(check).toBeEnabled();
  };
  const flags = async () =>
    (await call<Flag[]>("careers.flags")).filter((f) => f.kind === "money" && f.state === "open");
  const relations = async () => {
    const payment = await call<ObjectRecord>("objects.get", { id: entry.id, links: true });
    return payment.links
      ?.filter((l) => l.type === "candidate" && l.direction === "in")
      .map((l) => l.rel)
      .sort();
  };
  const books = async () => (await call<Summary>("money.summary")).received;
  return {
    row,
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
  await expect(d.row).toContainText("Unverified by provider");
  expect(provider.requests).toEqual([identify, create, read]);
  await d.check.click();
  await expect(d.row.getByText("Confirmed by provider", { exact: true })).toBeVisible();
  await expect(d.check).toHaveCount(0);
  await expect(d.payments.getByRole("status")).toHaveCount(0);
  expect(await d.flags()).toEqual([]);
  expect(await d.relations()).toEqual(["confirmed_payments", "payment"]);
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
  expect(await d.relations()).toEqual(["confirmed_payments", "payment"]);
  expect(await d.flags()).toEqual([]);
  expect(await d.books()).toEqual(before);
  expect(provider.requests).toEqual([identify, create, read, read]);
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
    expect(await d.relations()).toEqual(["payment"]);
    expect(await d.flags()).toMatchObject([{ candidate_id: d.person.id }]);
  }
  expect(provider.requests).toEqual([identify, create, read, read]);
  await d.call("connections.remove", { id: d.account });
  await d.connect("fixture_birch");
  provider.answer = "paid";
  await page.reload();
  await d.unresolved();
  expect(provider.requests).toEqual([identify, create, read, read, identify]);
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
  expect(provider.requests).toEqual([identify, create, read]);
});
