---
id: our-invoice
title: "Our invoice to a client"
channel: email
audience: client
purpose: "The covering note for the desk's monthly invoice, listing the reminders sent and the items closed in the month it covers. It goes once you have issued the invoice and approved the note."
subject: "Invoice {{ invoice.fields.number }} from {{ params.business_name }} for {{ month(bill.period) }}"
approval: always
variables: [fields, params, bill, invoice, sent, closed]
---
Hello {{ fields.contact_name? }},

Here is our invoice {{ invoice.fields.number }} for {{ month(bill.period) }}. It is dated {{ date(invoice.fields.issue_date) }} and should be paid by {{ date(invoice.fields.due_date) }}.

{{#each invoice.fields.lines}}- {{ item.description }}: {{ money(item.unit_minor * item.qty / 100) }}
{{/each}}
Amount before GST: {{ money(invoice.fields.taxable) }}
{{#if invoice.fields.tax > 0}}GST, as {{#if invoice.fields.tax_treatment == 'igst'}}IGST{{else}}CGST and SGST{{/if}}: {{ money(invoice.fields.tax) }}
{{/if}}Amount to pay: {{ money(invoice.fields.total) }}

This is what we did for you in {{ month(bill.period) }}:

{{#if len(sent.rows) == 0}}- We sent no reminder, because no date of yours came to thirty, fourteen, seven or one day away in the month.
{{else}}{{#each sent.rows}}- A reminder about {{ item.fields.label }}, sent when its date was {{ item.fields.days_before }} {{#if item.fields.days_before == 1}}day{{else}}days{{/if}} away.
{{/each}}{{/if}}{{#if len(closed.rows) == 0}}- No item was closed with an acknowledgement.
{{else}}{{#each closed.rows}}- Closed on {{ date(item.fields.done_on) }}: {{ item.fields.what }}, acknowledgement {{ item.fields.ack_reference }}.
{{/each}}{{/if}}
The PDF of the invoice is attached to this email.

Pay to {{ params.payment_details }} and write {{ invoice.fields.number }} on the payment.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
