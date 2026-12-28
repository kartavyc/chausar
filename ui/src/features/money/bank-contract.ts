import type { BankLine, ConfirmInput, Object as RecordRow, Suggestion } from "@/contracts";

export type StatementLine = BankLine & { source?: "owner_csv" | "imported_csv" };
type Buyer = { buyer_id?: string | null; buyer_title?: string | null };

export type ReceiptMatch = Buyer & {
  payment: string;
  choice: string;
  received_on: string;
  date_matches: boolean;
  reference_matches: boolean;
  reference_differs: boolean;
  status: "can_link" | "already_linked" | "not_cleared";
  invoices: (Buyer & { id: string; number?: string | null; minor: number })[];
};

export type BankReview = {
  line: StatementLine;
  receipts: ReceiptMatch[];
  invoices: (Suggestion & Buyer)[];
  proof: string;
};

// Keep the new matching actions typed until the engine regenerates the contracts.
export type BankReconciliationOps = {
  "money.bank_review": { input: { line: string }; output: BankReview };
  "money.bank_link": {
    input: { line: string; receipt: string; review: string };
    output: StatementLine;
  };
  "money.bank_confirm": { input: ConfirmInput & { review?: string }; output: RecordRow };
};
