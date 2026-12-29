import { createServer } from "node:http";
import type { ConnectStep } from "../../src/contracts";
import { expect, test as base } from "./fixtures";
import { listenLocal } from "./loopback";

// One fictional Razorpay link on this computer. Only the provider's answer changes between checks.
export const amount = { minor: 12345, currency: "INR" };
export const link = "plink_cedar";
export const detail = "GET /v1/payments/pay_cedar";
const path = "/v1/payment_links";
export const identify = `GET ${path}?count=1`;
export const read = `GET ${path}/${link}`;
export const create = `POST ${path}`;
export type Provider = {
  url: string;
  requests: string[];
  answer: "unpaid" | "paid" | "amount" | "currency" | "offline" | "reversed" | "unknown";
};

export const test = base.extend<{ provider: Provider }>({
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
      if (request === detail && made && provider.answer !== "offline") {
        return res.end(
          JSON.stringify({
            id: "pay_cedar",
            amount: made.amount,
            currency: made.currency,
            captured: true,
            status: provider.answer === "reversed" ? "refunded" : "captured",
            amount_refunded:
              provider.answer === "unknown" ? null : provider.answer === "reversed" ? made.amount : 0,
          }),
        );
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

export async function lodge(
  call: <T = unknown>(op: string, input?: object) => Promise<T>,
  provider: Provider,
  candidate: string,
  recorded = amount,
) {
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
  expect(
    await call("razorpay.create_link", {
      amount,
      description: "Fictional job search",
      reference: candidate,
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
  return { account, connect, entry };
}
