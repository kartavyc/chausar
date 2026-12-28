import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, expect, it, vi } from "vitest";
import { BankMatchOptions, statementSource } from "@/features/money/bank-match";
import type { BankReview, ReceiptMatch } from "@/contracts";
import { prefs } from "@/kit/prefs";

const line = {
  id: "bnk_test",
  on_date: "2026-01-06",
  amount_minor: 25_000,
  currency: "INR",
  description: "Synthetic transfer",
  state: "unmatched",
  source: "owner_csv" as const,
};

const receipt: ReceiptMatch = {
  payment: "rec_test_a",
  receipt_version: 1,
  choice: "receipt_fixture",
  received_on: line.on_date,
  date_matches: true,
  reference_matches: false,
  reference_differs: false,
  status: "can_link",
  invoices: [{ id: "rec_invoice_fixture", number: "INV/0001", minor: 25_000 }],
  buyer_title: "Juniper Calibration",
};

const invoice = {
  line: line.id,
  invoice: "rec_invoice_fixture",
  invoice_version: 1,
  buyer_title: "Juniper Calibration",
  number: "INV/0001",
  score: 60,
  balance_minor: 75_000,
  reasons: ["The amount is exactly what is left to pay."],
};

function view(receipts: ReceiptMatch[], canLink = true) {
  const choose = vi.fn();
  const review: BankReview = { line, receipts, invoices: receipts.length ? [] : [invoice], proof: "fixture" };
  const html = renderToStaticMarkup(
    <BankMatchOptions review={review} canLink={canLink} canRecord choose={choose} />,
  );
  expect(choose).not.toHaveBeenCalled();
  return html;
}

afterEach(() => prefs.set((previous) => ({ ...previous, language: "en" })));

it("offers review for each possible receipt and withholds the new-payment action", () => {
  const html = view([
    receipt,
    { ...receipt, payment: "rec_test_b", reference_matches: true },
    { ...receipt, payment: "rec_test_c", status: "already_linked" },
  ]);
  expect(html.match(/Review receipt/g)).toHaveLength(2);
  expect(html).toContain("Same amount and date");
  expect(html).toContain("Matching transfer reference");
  expect(html).toContain("Already linked to a statement line");
  expect(html).toContain("Juniper Calibration");
  expect(html).not.toContain("Record new payment");
  expect(html).not.toContain("Review new payment");
  expect(view([receipt], false)).not.toContain("Review receipt");
});

it("shows the distinct new-payment review and labels owner CSVs in Hindi", () => {
  prefs.set((previous) => ({ ...previous, language: "hi" }));
  expect(statementSource(line)).toBe("मालिक की दी हुई CSV फ़ाइल");
  expect(statementSource({ ...line, source: "imported_csv" })).toBe("आयात की गई CSV फ़ाइल");
  const html = view([]);
  expect(html).toContain("नए भुगतान की समीक्षा करें");
  expect(html).toContain("रकम बकाया के बराबर है।");
  expect(view([receipt])).toContain("रसीद की समीक्षा करें");
});
