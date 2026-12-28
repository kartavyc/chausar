---
id: invoice-note
title: Private note for the issued QA invoice
channel: document
audience: client
purpose: Identify the issued fee for the acknowledged baseline round.
subject: "Invoice {{ invoice.fields.number }} for the release QA round"
approval: always
variables: [invoice, params]
---
Hello,

Invoice {{ invoice.fields.number }}, issued {{ date(invoice.fields.issue_date) }}, covers the agreed functional QA round and its included targeted fix check. The total is {{ money(invoice.fields.total) }} and is due {{ date(invoice.fields.due_date) }}.

Please use the issued invoice provided with this note for payment details. If anything differs from the agreement, reply through our private route so we can check it with you.

Regards,
{{ params.desk_name }}
