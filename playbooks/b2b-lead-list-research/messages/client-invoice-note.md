---
id: client-invoice-note
title: "Our invoice to a client"
channel: email
audience: client
purpose: "The covering note for the desk's invoice for one list. It is written from the issued invoice (its number, date and due date), cannot be written before the invoice is issued, goes with the invoice as a PDF, and goes once you have approved it."
subject: "{{ params.business_name }}: invoice {{ invoice.fields.number }} for the list {{ fields.name }}"
approval: always
variables: [fields, params, client, bill, invoice, metrics, rows]
---
Hello {{ client.contact_name? }},

Invoice {{ invoice.fields.number }} is for the list {{ fields.name }}. It carries the date {{ date(invoice.fields.issue_date) }} and falls due on {{ date(invoice.fields.due_date) }}.

{{#each invoice.fields.lines}}- {{ item.description }}, {{ item.qty }} at {{ money(item.unit_minor / 100) }} each, makes {{ money(item.unit_minor * item.qty / 100) }}
{{/each}}
The amount{{#if invoice.fields.tax > 0}} before GST{{/if}} is {{ money(invoice.fields.taxable) }}.
{{#if invoice.fields.tax > 0}}GST on it is {{ money(invoice.fields.tax) }}.
{{else}}No GST is charged on it.
{{/if}}The total you are asked to pay is {{ money(invoice.fields.total) }}.

{{ coalesce(metrics.rows_delivered, 0) }} rows are charged, one for each of these companies, which are still on the list with a contact point:
{{#each rows}}- {{ item.fields.company }}
{{/each}}
A row that bounced and has not been replaced, a row taken off the list at a request to be left alone and a company listed with no published contact point are not charged.

The invoice itself is attached to this email as a PDF.

To pay, use {{ params.payment_details }} and quote {{ invoice.fields.number }}.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
