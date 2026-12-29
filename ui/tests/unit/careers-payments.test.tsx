import { renderToStaticMarkup } from "react-dom/server";
import type { ReactNode } from "react";
import { afterEach, expect, it, vi } from "vitest";
import { CustomerPaymentHistory, PaymentReviews } from "@/features/careers/payment-review";
import { prefs } from "@/kit/prefs";

const fixture = vi.hoisted(() => ({
  owner: true,
  status: "confirmed",
  last: "confirmed",
  enabled: false,
  send: vi.fn(),
}));
vi.mock("@/shell/role", () => ({ useOwner: () => fixture.owner, useCan: () => () => fixture.owner }));
vi.mock("@/shell/router", async (original) => ({
  ...(await original<typeof import("@/shell/router")>()),
  Link: ({ to, children }: { to: string; children: ReactNode }) => <a href={to}>{children}</a>,
}));
vi.mock("@/shell/panel", () => ({ openPanel: vi.fn() }));
vi.mock("@/engine", () => ({
  useHas: () => true,
  useAction: (op: string) => ({
    mutate: (input: unknown) => fixture.send(op, input),
  }),
  useOp: (_op: string, _input: unknown, options: { enabled: boolean }) => {
    fixture.enabled = options.enabled;
    // Deliberately return stale cached owner data after access is revoked.
    return {
      data: [
        {
          candidate_id: "mira",
          name: "Mira Example",
          reference: "plink_cedar",
          payment_id: "pm_cedar",
          provider_payment_id: "pay_41",
          amount: { minor: 12345, currency: "INR" },
          status: fixture.status,
          first_confirmed_at: Date.UTC(2026, 11, 12, 10),
          last_confirmed_at: Date.UTC(2026, 11, 15, 10),
          checked_at: Date.UTC(2026, 11, 24, 10),
          last_result: fixture.last,
          last_result_at: Date.UTC(2026, 11, 22, 10),
        },
      ],
    };
  },
}));

const original = prefs.get();
afterEach(() => {
  fixture.owner = true;
  fixture.status = fixture.last = "confirmed";
  prefs.set(original);
  expect(fixture.send).not.toHaveBeenCalled();
});

it("separates original proof, reversal and unavailable provider from the saved report in both languages", () => {
  const report = () => renderToStaticMarkup(<PaymentReviews candidate="mira" />);
  expect(report()).toContain("Confirmed by provider");
  fixture.status = fixture.last = "reversed";
  expect(report()).toContain("Compare the refund");
  fixture.status = "unavailable";
  const html = report();
  expect(html).toContain("Current status unknown");
  expect(html).toContain("First confirmed 12 Dec 2026");
  expect(html).toContain("Last confirmed 15 Dec 2026");
  expect(html).toContain("Last provider update · Payment reversed · 22 Dec 2026");
  expect(html).toContain("Checked 24 Dec 2026");
  expect(html).toContain("Refresh payment status");
  expect(html).not.toContain("Confirmed by provider");
  prefs.set({ ...original, language: "hi" });
  expect(report()).toContain("भुगतान वापस हुआ");
  expect(report()).toContain("मौजूदा स्थिति का पता नहीं है");
});

it("shows how to recover on the dashboard but drops cached details when owner access goes away", () => {
  const dashboard = () => renderToStaticMarkup(<PaymentReviews />);
  fixture.status = "disconnected";
  const html = dashboard();
  expect(html).toContain("Reconnect the account");
  expect(html).toContain("pay_41");
  expect(html).toContain("₹123.45");
  expect(html).toContain('href="/careers/people/mira"');
  expect(fixture.enabled).toBe(true);
  fixture.owner = false;
  expect(dashboard()).toBe("");
  expect(fixture.enabled).toBe(false);
});

it("keeps a customer's payment history on the exact record", () => {
  fixture.status = fixture.last = "disputed";
  const matching = renderToStaticMarkup(<CustomerPaymentHistory payment="pm_cedar" />);
  expect(matching).toContain("Payment disputed");
  expect(matching).toContain("pay_41");
  expect(renderToStaticMarkup(<CustomerPaymentHistory payment="pm_other" />)).toBe("");
});
