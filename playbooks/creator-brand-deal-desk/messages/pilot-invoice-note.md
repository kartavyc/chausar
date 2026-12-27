---
id: pilot-invoice-note
title: Invoice for the creator desk pilot
channel: email
audience: client
purpose: Accompany the issued desk-service invoice when the owner sends it.
subject: "Desk invoice {{ invoice.fields.number }}"
approval: always
variables: [invoice, fields]
---
Hello {{ fields.signer }},

I’ve attached invoice {{ invoice.fields.number }} for the one-deal desk pilot for {{ fields.studio }}. It was issued on {{ date(invoice.fields.issue_date) }} and is due on {{ date(invoice.fields.due_date) }}. The total on the attached invoice is {{ money(invoice.fields.total) }}.

The invoice covers the desk service we agreed. If you have a question about the scope or the amount, please let me know so we can review it together.
