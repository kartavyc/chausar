---
id: finance-follow-up
title: Sponsor invoice status
channel: email
audience: client_customer
purpose: Ask the verified finance contact about the outstanding balance in an invoice they already received.
subject: "Payment status for {{ fields.invoice_no }}"
approval: always
variables: [fields, creator, balance, stage]
---
Hello,

I’m checking payment for invoice {{ fields.invoice_no }} to {{ fields.entity }}, issued {{ fields.issued_on }} and due {{ fields.due_on }}. The invoice total was {{ fields.gross }}.{{#if fields.cleared > 0}} I’ve matched {{ fields.cleared }} in cleared credits.{{/if}} The balance in my records is {{ money(balance) }}.

{{#if stage == 1}}Could you confirm that finance has everything it needs to process the balance and let me know the expected payment date?{{else}}{{#if stage == 2}}Could you send an updated payment date and tell me whether anything is holding up approval?{{else}}Please confirm the payment date or tell me which part of the invoice needs review so I can take it up with the campaign contact.{{/if}}{{/if}} If payment has already left, please share the remittance reference so I can match it.

Thank you,
{{ creator.signer }}
{{ creator.studio }}
