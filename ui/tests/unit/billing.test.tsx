import { renderToStaticMarkup } from "react-dom/server";
import { Details } from "@/features/billing/details";
import type { BillingSnapshot } from "@/contracts";

import { describe, expect, it } from "vitest";
import { reviewPage } from "@/features/billing/review";

const connection = { id: "current", origin: "https://billing.example.test", account: "one", server: "here" };
const request = { connection: connection.id, revision: 3, kind: "checkout" as const, plan: "annual" };
const page = connection.origin + "/review/plan?account=one&server=here&revision=3&plan=annual";

describe("provider review links", () => {
  it("opens only the selected account, server and plan at the terms just checked", () => {
    expect(reviewPage(page, connection, request)).toBe(page);
    expect(reviewPage(page, connection, { ...request, connection: "previous" })).toBeUndefined();
    for (const changed of [
      page.replace("one", "two"),
      page.replace("here", "there"),
      page.replace("3", "4"),
      page.replace("annual", "monthly"),
      page.replace("https:", "http:"),
      page.replace("billing.", "other."),
      page.replace("billing.", "user@billing."),
      page.replace("/review/", "//"),
      page + "&plan=monthly",
      page + "#fragment",
      "javascript:alert(1)",
    ])
      expect(reviewPage(changed, connection, request)).toBeUndefined();
  });
});

it("distinguishes missing figures from zero and does not invent provider actions", () => {
  const view: BillingSnapshot = {
    account: connection.account,
    server: connection.server,
    revision: 3,
    as_of: 1_765_000_000_000,
    remaining_ms: 60000,
    live: false,
    subscription: "active",
    plans: [],
    actions: [],
    usage: [],
    transactions: [],
    personal_credits: null,
    server_credits: 0,
    fallback: "in_use",
    referrals: { code: "FRIEND", joined: 2, earned_credits: 4 },
  };
  const html = renderToStaticMarkup(<Details view={view} connection={connection} onError={() => {}} />);
  const words = html.replace(/<[^>]+>/g, " ");
  expect(words).toMatch(/Personal credits\s+Not reported/);
  expect(words).toMatch(/Server credits\s+0/);
  expect(words).toContain("FRIEND");
  expect(words).toContain("drawing on credits");
  expect(html).not.toContain("href=");
  expect(html).not.toContain("Buy credits");
});
