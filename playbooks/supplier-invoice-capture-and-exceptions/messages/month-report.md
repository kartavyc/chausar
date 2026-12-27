---
id: month-report
title: The month's report
channel: email
audience: client
purpose: One month's supplier invoices checked against the GSTR-2B, the invoices' own figures and the payables list, worked out in code. The things to act on come first, then the lines that explain the whole difference in tax, then what could not be checked. Every item names its row.
subject: "{{ client.business_name }}: supplier invoices for {{ month(fields.month) }} checked"
approval: always
variables: [fields, params, client, r]
---
Hello {{ client.contact_name? }},

This is {{ month(fields.month) }}, checked in code from the files you sent: {{ fields.register_file }}, your purchase register ({{ fields.lines_count }} lines, {{ fields.invoices_count }} invoices), and {{ fields.b2b_file }}, the GSTR-2B ({{ fields.b2b_rows }} lines, {{ fields.b2b_invoices }} invoices){{#if fields.has_payables}}, with your payables list {{ fields.payables_file }}{{/if}}. Each item names the row of your file it comes from.

What to do first

1. Invoices your suppliers have not filed. {{#if fields.not_in_2b_count > 0}}{{ r.head_not_in_2b }} Ask these suppliers to file them; your CA decides what it means for your credit.
{{#each r.not_in_2b}}   - {{ item }}
{{/each}}{{else}}Every invoice in your register is in the GSTR-2B.
{{/if}}
2. Invoices you have not booked. {{#if fields.only_in_2b_count > 0}}{{ r.head_only_in_2b }} Find the bill and book it, or tell your CA if it is not yours.
{{#each r.only_in_2b}}   - {{ item }}
{{/each}}{{else}}Every invoice in the GSTR-2B is in your register.
{{/if}}
3. Corrections in your books. {{#if len(r.fix) > 0}}{{ r.head_fix }}
{{#each r.fix}}   - {{ item }}
{{/each}}{{else}}None found.
{{/if}}
4. Supplier bills unpaid for a long time. {{#if not fields.has_payables}}We had no payables list for {{ month(fields.month) }}, so this is not checked.
{{else}}{{#if fields.bills_due_count > 0}}{{ r.head_bills }}
{{#each r.bills}}   - {{ item }}
{{/each}}{{else}}No bill in your payables list is within {{ params.warn_before_days }} days of the {{ params.unpaid_limit_days }} days your CA gave us.
{{/if}}{{/if}}
How the tax in your register and in the GSTR-2B differ

- Your register has {{ fields.register_tax }} of tax.
- The GSTR-2B has {{ fields.b2b_tax }} of tax.
- {{ r.gap_total }} It is made up of:
{{#each r.gap}}  - {{ item }}
{{/each}}
{{#if len(r.supplier) > 0}}Invoices in both whose figures differ

Ask the supplier which figure is right, or correct your books.
{{#each r.supplier}}- {{ item }}
{{/each}}
{{/if}}{{#if len(r.written) > 0}}Matched although the invoice number is written differently

{{#each r.written}}- {{ item }}
{{/each}}
{{/if}}{{#if len(r.ca) > 0}}For your CA to look at

This is what the files say, not advice. Your CA decides what each one means.
{{#each r.ca}}- {{ item }}
{{/each}}
{{/if}}What we could not check

{{#each r.unchecked}}- {{ item }}
{{/each}}
If an item has an explanation, such as an invoice booked under another number, reply and tell us and we will note it. We do not file returns or give tax advice; every item here is information from your files.

Regards,
{{ params.owner_name }}
{{ params.business_name }}
