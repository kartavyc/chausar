---
id: our-invoice
title: Our invoice to a shop
channel: email
audience: client
purpose: The covering note for the desk's monthly invoice, written from the issued invoice (its number, date and due date) and listing every line. It cannot be written before the invoice is issued, it carries the invoice's PDF, and it goes once you have approved it.
subject: "{{ params.business_name }}: invoice {{ invoice.fields.number }}, posts for {{ month(bill.period) }}"
approval: always
variables: [fields, params, bill, invoice]
---
Hello {{ fields.contact_name? }},

Invoice {{ invoice.fields.number }} is attached. It covers the posts we made for {{ fields.name }} in {{ month(bill.period) }}, and it is dated {{ date(invoice.fields.issue_date) }} with {{ date(invoice.fields.due_date) }} as the day to pay by.

Line by line:
{{#each invoice.fields.lines}}- {{ money(item.unit_minor * item.qty / 100) }}: {{ item.description }}
{{/each}}
{{#if fields.full_charge_period == bill.period}}{{ fields.full_charge_posts }} of the {{ params.posts_in_plan }} posts of {{ month(bill.period) }} were ours to do and did not go out, as the month's report lists. We have still charged the month in full, because the fee covers the planning, the writing and the daily checks as well as the posting. If you think the count should lower it, write back and we will look at it together.

{{/if}}{{#if invoice.fields.tax > 0}}The amount before GST is {{ money(invoice.fields.taxable) }}, and GST ({{#if invoice.fields.tax_treatment == 'igst'}}IGST{{else}}CGST and SGST{{/if}}) adds {{ money(invoice.fields.tax) }}.
{{else}}No GST has been added.
{{/if}}The total to pay is {{ money(invoice.fields.total) }}.

Payment goes to {{ params.payment_details }}. Please quote {{ invoice.fields.number }} so we can match it.

If any line looks wrong against the month's report, write back and we will look at it together.

Thank you,
{{ params.owner_name }}
{{ params.business_name }}
