---
id: invoice-note
title: Issued setup invoice
channel: email
audience: client
purpose: Cover note for a setup invoice issued by the service owner.
subject: "Setup invoice {{ invoice.fields.number }}"
approval: always
variables: [invoice, fields, params]
---
Hello {{ fields.firm }} team,

The attached setup invoice {{ invoice.fields.number }} was issued on {{ date(invoice.fields.issue_date) }} and is due on {{ date(invoice.fields.due_date) }}. The total shown on the invoice is {{ money(invoice.fields.total) }}. The invoice names the agreed setup and shows any taxes applied.

Please refer to that invoice if you have a question about the fee.

{{ params.service_name }}
