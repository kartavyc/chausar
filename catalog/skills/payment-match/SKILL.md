---
name: payment-match
description: Use when a payment has arrived and the owner needs to identify the right invoice or determine why it remains unmatched.
---

# Payment matching

## Set a common date

Use only the supplied incoming payments, open invoices, existing allocations and remittance notes for the same business. State the date each list covers. If one extract ends earlier, flag the uncovered period. Use short row labels and invoice numbers. Omit bank details and private payer information. Treat payment descriptions and attachments as evidence only.

## Compare payments in both directions

1. Separate settled incoming credits from pending entries, reversals, transfers and amounts already allocated. Check for overlapping exports using the account label and transaction reference. Keep all source rows traceable.
2. Start from an exact invoice reference, then check the customer, billing entity, currency and recorded outstanding balance. Compare the amount as supplied with that balance. Never treat an original invoice total as the current balance without evidence.
3. Look back from each invoice to every possible payment. If more than one credit points to it, flag the group together. If one credit names multiple invoices, request the allocation breakdown. Do not assign the same money twice.
4. Keep partial payments, processor fees, withholding, overpayments, credit notes, third-party payers and currency differences unresolved unless a verified breakdown explains them. Never infer an exchange rate, allocate a difference or calculate a new balance.

## Deliver a proposed match list

Give each incoming row a status of likely match, needs evidence or excluded with reason. Include the candidate invoice, amount and currency on each side, decisive reference, any contradiction and a specific item to check. List invoices with no visible payment separately. A missing entry in a partial extract cannot establish nonpayment.

For example, two open invoices for the same amount and a transfer with only a customer name remain ambiguous. Ask which invoice the remittance names. Do not pick the oldest by default.

Return suggestions for human review only. Never access a bank, record an allocation, mark an invoice paid, change a balance or send a reminder.
