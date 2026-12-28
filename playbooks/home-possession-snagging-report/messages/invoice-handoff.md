---
id: invoice-handoff
title: Note for an issued documentation invoice
channel: document
audience: client
purpose: Explain the fixed fee and identify the issued invoice the owner will share privately.
subject: "Invoice {{ invoice.fields.number }} for your walkthrough report"
approval: always
variables: [invoice, params]
---
Hello,

Invoice {{ invoice.fields.number }}, issued {{ date(invoice.fields.issue_date) }}, is for the agreed home possession documentation and signed baseline handover. The total due is {{ money(invoice.fields.total) }}, payable by {{ date(invoice.fields.due_date) }}.

Please use the issued invoice shared with this note for the billing and payment details. If the fee differs from your agreed scope, reply privately so we can review it with you.

Regards,
{{ params.desk_name }}
