---
id: invoice-handoff
title: Accompany the issued service invoice
channel: document
audience: client
purpose: Read the number, due date and total from the issued invoice for the owner to share with its PDF.
subject: "Invoice {{ invoice.fields.number }} for {{ location.location_label }}"
approval: always
variables: [invoice, location, fields, params]
---
Hello,

Here is invoice {{ invoice.fields.number }} for the profile work we handed over for {{ location.location_label }}, covering {{ date(fields.month_start) }} through {{ date(fields.month_end) }}. The invoice was issued on {{ date(invoice.fields.issue_date) }}. The total is {{ money(invoice.fields.total) }}, due on {{ date(invoice.fields.due_date) }}.

The PDF in this handoff contains the service line and billing details. Please reply if a detail or the agreed scope needs checking, quoting the invoice number.

{{ params.desk_name }}
