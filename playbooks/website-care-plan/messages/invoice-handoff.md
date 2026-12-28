---
id: invoice-handoff
title: Issued website care invoice cover
channel: document
audience: client
purpose: Accompany the finished PDF that the owner shares using the agreed private route.
subject: "Website care invoice {{ invoice.fields.number }}"
approval: always
variables: [invoice, fields, params]
---
Hello,

Invoice {{ invoice.fields.number }} was issued on {{ date(invoice.fields.issue_date) }} for the website care report covering {{ date(fields.period_from) }} through {{ date(fields.period_through) }}. The total is {{ money(invoice.fields.total) }}, due on {{ date(invoice.fields.due_date) }}.

The issued PDF has the billing and service details. Please quote the invoice number when asking about the amount or the agreed scope.

{{ params.desk_name }}
